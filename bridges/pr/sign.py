#!/usr/bin/env python3
"""Signs the panel (panel/META-INF/signatures.xml): run it after every change there.

Adobe's programs load a bundle whose files are the ones its certificate signed, whoever made the
certificate; without one, only with their debug switch on. So the key is made for one signature
and thrown away. `cargo test -p bae-interop-edit --test premiere_scripts` says when the signature
is not of these files."""
import base64, hashlib, subprocess, tempfile
from pathlib import Path
from urllib.parse import quote

PANEL = Path(__file__).resolve().parent / "panel"
OUT = PANEL / "META-INF" / "signatures.xml"
DSIG = "http://www.w3.org/2000/09/xmldsig#"
C14N = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315"
SHA256 = "http://www.w3.org/2001/04/xmlenc#sha256"


def digest(data):
    return base64.b64encode(hashlib.sha256(data).digest()).decode()


def inherits(xml):
    """The element with the namespace that the signature around it gives it."""
    name = xml[1:].split(">")[0].split(" ")[0]
    return xml.replace(f"<{name}", f'<{name} xmlns="{DSIG}"', 1)


def canonical(xml):
    out = subprocess.run(["xmllint", "--c14n", "-"], input=xml.encode(), capture_output=True, check=True)
    return out.stdout


def main():
    files = sorted(p.relative_to(PANEL) for p in PANEL.rglob("*") if p.is_file() and p != OUT)
    references = "".join(
        f'<Reference URI="{quote(p.as_posix())}"><DigestMethod Algorithm="{SHA256}"/><DigestValue>{digest((PANEL / p).read_bytes())}</DigestValue></Reference>'
        for p in files)
    manifest = f'<Manifest Id="PackageContents">{references}</Manifest>'
    signed = (f'<SignedInfo><CanonicalizationMethod Algorithm="{C14N}"/><SignatureMethod Algorithm="{DSIG}rsa-sha1"/>'
              f'<Reference Type="{DSIG}Manifest" URI="#PackageContents"><Transforms><Transform Algorithm="{C14N}"/></Transforms>'
              f'<DigestMethod Algorithm="{SHA256}"/><DigestValue>{digest(canonical(inherits(manifest)))}</DigestValue></Reference></SignedInfo>')
    with tempfile.TemporaryDirectory() as d:
        key, cert = Path(d) / "key.pem", Path(d) / "cert.der"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256", "-days", "10950", "-subj", "/CN=BAE",
                        "-keyout", str(key), "-out", str(cert), "-outform", "DER"], check=True, capture_output=True)
        text = canonical(inherits(signed))
        value = subprocess.run(["openssl", "dgst", "-sha1", "-sign", str(key)], input=text, capture_output=True, check=True).stdout
        certificate = base64.b64encode(cert.read_bytes()).decode()
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(
        f'<signatures><Signature xmlns="{DSIG}" Id="PackageSignature">{signed}<SignatureValue Id="PackageSignatureValue">'
        f'{base64.b64encode(value).decode()}</SignatureValue><KeyInfo><X509Data><X509Certificate>{certificate}</X509Certificate></X509Data></KeyInfo>'
        f'<Object>{manifest}</Object></Signature></signatures>')
    print(f"{len(files)} files signed")


main()
