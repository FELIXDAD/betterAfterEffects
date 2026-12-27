//! A plug-in that waits for the user is said over Home, too: that is what shows after the start,
//! when the plug-ins are read.

use super::*;
use crate::plugin_waits::{SHOW, notice};

#[test]
fn a_plugin_that_waits_is_said_over_home() {
    let waiting = bae_aex::windows::Waiting {
        plugin: "folder/Some Glow.aex".into(),
        says: "Enter your licence".into(),
        asks: true,
    };
    for home in [true, false] {
        let mut h = gui();
        if home {
            h.state_mut().workspace.start_without_project();
        }
        settle(&mut h);
        assert_eq!(find_text(&h, "Welcome to BAE").is_some(), home);
        let (text, action) = notice(&waiting);
        let (link, status) = (action.label.clone(), &mut h.state_mut().status);
        status.say(text.clone());
        (status.notice_action, status.notice_stays) = (Some(action), true);
        settle(&mut h);
        assert_eq!(find_texts(&h, |t| t == text).len(), 1, "home {home}");
        h.state_mut().dispatched.clear();
        let at = find_text(&h, &link).expect("the link").center();
        click_at(&mut h, at);
        settle(&mut h);
        let dispatched = &h.state().dispatched;
        assert_eq!(dispatched.len(), 1, "home {home}: {dispatched:?}");
        assert_eq!(dispatched[0].id, SHOW);
        assert_eq!(dispatched[0].params["plugin"], "folder/Some Glow.aex");
        assert_eq!(find_text(&h, "Welcome to BAE").is_some(), home);
    }
}
