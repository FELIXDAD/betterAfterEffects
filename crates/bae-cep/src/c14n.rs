//! Canonical XML 1.0 without comments
//! (`http://www.w3.org/TR/2001/REC-xml-c14n-20010315`) of one element and
//! what it holds: the bytes an XML signature digests and signs.

use roxmltree::{Node, NodeType};

/// `element` in canonical form: the namespaces in scope declared on it
/// (once, on the outermost element that has them), attributes sorted,
/// empty elements as start and end tags, special characters escaped.
pub fn canonical(element: Node<'_, '_>) -> String {
    let mut out = String::new();
    write(element, &[], false, &mut out);
    out
}

/// [`canonical`] without the whitespace-only text between elements: what
/// newer ZXPSignCmd versions digest and sign before they indent the file
/// (AE's own bundles are signed so, and AE loads them).
pub fn compact(element: Node<'_, '_>) -> String {
    let mut out = String::new();
    write(element, &[], true, &mut out);
    out
}

fn write<'a>(
    element: Node<'a, '_>,
    rendered: &[(&'a str, &'a str)],
    compact: bool,
    out: &mut String,
) {
    let mut scope: Vec<(&str, &str)> = element
        .namespaces()
        .filter(|ns| ns.name() != Some("xml"))
        .map(|ns| (ns.name().unwrap_or(""), ns.uri()))
        .collect();
    scope.sort_unstable();
    let name = qualified(
        element,
        element.tag_name().namespace(),
        element.tag_name().name(),
    );
    out.push('<');
    out.push_str(&name);
    for &(prefix, uri) in &scope {
        if rendered.contains(&(prefix, uri)) {
            continue;
        }
        if prefix.is_empty() {
            out.push_str(" xmlns=\"");
        } else {
            out.push_str(" xmlns:");
            out.push_str(prefix);
            out.push_str("=\"");
        }
        escape(uri, true, out);
        out.push('"');
    }
    let mut attributes: Vec<_> = element.attributes().collect();
    attributes.sort_by_key(|a| (a.namespace().unwrap_or(""), a.name()));
    for attribute in attributes {
        out.push(' ');
        out.push_str(&qualified(element, attribute.namespace(), attribute.name()));
        out.push_str("=\"");
        escape(attribute.value(), true, out);
        out.push('"');
    }
    out.push('>');
    for child in element.children() {
        match child.node_type() {
            NodeType::Element => write(child, &scope, compact, out),
            NodeType::Text => {
                let text = child.text().unwrap_or_default();
                if !(compact && text.trim().is_empty()) {
                    escape(text, false, out);
                }
            }
            NodeType::PI => {
                if let Some(pi) = child.pi() {
                    out.push_str("<?");
                    out.push_str(pi.target);
                    if let Some(value) = pi.value {
                        out.push(' ');
                        out.push_str(value);
                    }
                    out.push_str("?>");
                }
            }
            NodeType::Root | NodeType::Comment => {}
        }
    }
    out.push_str("</");
    out.push_str(&name);
    out.push('>');
}

/// `local` with the prefix `element` has for namespace `uri`.
fn qualified(element: Node<'_, '_>, uri: Option<&str>, local: &str) -> String {
    match uri.and_then(|uri| element.lookup_prefix(uri)) {
        Some(prefix) if !prefix.is_empty() => format!("{prefix}:{local}"),
        _ => local.to_owned(),
    }
}

/// C14N's escapes: `&`, `<`, `>` and CR in text; `&`, `<`, `"`, tab, LF
/// and CR in attribute values.
fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match (c, attribute) {
            ('&', _) => out.push_str("&amp;"),
            ('<', _) => out.push_str("&lt;"),
            ('>', false) => out.push_str("&gt;"),
            ('"', true) => out.push_str("&quot;"),
            ('\t', true) => out.push_str("&#x9;"),
            ('\n', true) => out.push_str("&#xA;"),
            ('\r', _) => out.push_str("&#xD;"),
            (c, _) => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_in_canonical_form() {
        let text = "<doc xmlns=\"urn:d\" xmlns:p=\"urn:p\">\n  <e b=\"2\" a='&lt;1&gt; \"q\"' p:z=\"z\"/>\n  <p:f>x &amp; y &gt; z</p:f>\n  <!-- gone --><?pi data?>\n</doc>";
        let doc = roxmltree::Document::parse(text).unwrap();
        let root = doc.root_element();
        assert_eq!(
            canonical(root),
            "<doc xmlns=\"urn:d\" xmlns:p=\"urn:p\">\n  <e a=\"&lt;1> &quot;q&quot;\" b=\"2\" p:z=\"z\"></e>\n  <p:f>x &amp; y &gt; z</p:f>\n  <?pi data?>\n</doc>"
        );
        // An inner element declares what is in scope from outside.
        let e = root.first_element_child().unwrap();
        assert_eq!(
            canonical(e),
            "<e xmlns=\"urn:d\" xmlns:p=\"urn:p\" a=\"&lt;1> &quot;q&quot;\" b=\"2\" p:z=\"z\"></e>"
        );
    }
}
