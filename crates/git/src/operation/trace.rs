//! Which hook said no. Git tells it only in the events it writes for programs (`GIT_TRACE2_EVENT`, api-trace2: one JSON object a line, since 2.22).

use serde_json::Value;

/// The name of the last hook that git itself started and that failed. What the hooks started in turn writes into the same file and does not count.
pub(super) fn failed_hook(events: &[u8]) -> Option<String> {
    let mut session = None;
    let mut hooks = Vec::new();
    let mut failed = None;
    for line in events.split(|&byte| byte == b'\n') {
        let Ok(event) = serde_json::from_slice::<Value>(line) else { continue };
        let Some(sid) = event["sid"].as_str() else { continue };
        if session.get_or_insert_with(|| sid.to_owned()).as_str() != sid {
            continue;
        }
        match event["event"].as_str() {
            Some("child_start") if event["child_class"] == "hook" => {
                hooks.extend(event["child_id"].as_u64().zip(event["hook_name"].as_str().map(str::to_owned)));
            }
            Some("child_exit") if event["code"].as_i64() != Some(0) => {
                let id = event["child_id"].as_u64();
                failed = hooks.iter().rfind(|(hook, _)| Some(*hook) == id).map(|(_, name)| name.clone()).or(failed);
            }
            _ => {}
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_hook_that_failed_is_found() {
        let events = concat!(
            r#"{"event":"start","sid":"a"}"#,
            "\n",
            r#"{"event":"child_start","sid":"a","child_id":0,"child_class":"hook","hook_name":"pre-commit"}"#,
            "\n",
            r#"{"event":"child_start","sid":"a/b","child_id":1,"child_class":"hook","hook_name":"inner"}"#,
            "\n",
            r#"{"event":"child_exit","sid":"a/b","child_id":1,"code":1}"#,
            "\n",
            r#"{"event":"child_exit","sid":"a","child_id":0,"code":0}"#,
            "\n",
            r#"{"event":"child_start","sid":"a","child_id":1,"child_class":"editor"}"#,
            "\n",
            r#"{"event":"child_exit","sid":"a","child_id":1,"code":1}"#,
            "\n",
        );
        assert_eq!(failed_hook(events.as_bytes()), None);
        let more = concat!(
            r#"{"event":"child_start","sid":"a","child_id":2,"child_class":"hook","hook_name":"commit-msg"}"#,
            "\n",
            r#"{"event":"child_exit","sid":"a","child_id":2,"code":1}"#
        );
        assert_eq!(failed_hook(format!("{events}{more}").as_bytes()).as_deref(), Some("commit-msg"));
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..100)) {
            prop_assert_eq!(failed_hook(&bytes), None);
        }
    }
}
