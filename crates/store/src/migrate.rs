//! From the form of an older version to today's. The version of a document is the number of its steps and one more; every step is kept forever, so
//! that a file of any age can be read.

use serde_json::{Map, Value};

pub(crate) type Fields = Map<String, Value>;

/// Takes a document from one version to the next. None: it is not what that version wrote, so the file is damaged.
pub(crate) type Step = fn(Fields) -> Option<Fields>;

/// `settings.json`: version 1 is the only one so far.
pub(crate) const SETTINGS: &[Step] = &[];
/// `state.json`: version 1 is the only one so far.
pub(crate) const STATE: &[Step] = &[];

/// The version that `steps` lead to.
pub(crate) fn newest(steps: &[Step]) -> u64 {
    steps.len() as u64 + 1
}

/// Brings `fields` from `version` up to the newest.
pub(crate) fn raise(fields: Fields, version: u64, steps: &[Step]) -> Option<Fields> {
    let done = usize::try_from(version.checked_sub(1)?).ok()?;
    steps.get(done..)?.iter().try_fold(fields, |fields, step| step(fields))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const STEPS: &[Step] = &[
        |mut fields| {
            let name = fields.remove("name")?;
            fields.insert("title".into(), name);
            Some(fields)
        },
        |mut fields| {
            let title = fields.get("title")?.as_str()?.to_uppercase();
            fields.insert("title".into(), title.into());
            Some(fields)
        },
    ];

    fn fields(value: Value) -> Fields {
        let Value::Object(fields) = value else { panic!("no object") };
        fields
    }

    #[test]
    fn every_step_from_there_on_is_taken() {
        assert_eq!(newest(STEPS), 3);
        let raised = raise(fields(json!({ "name": "heron", "x": 1 })), 1, STEPS);
        assert_eq!(raised, Some(fields(json!({ "title": "HERON", "x": 1 }))));
        assert_eq!(raise(fields(json!({ "title": "heron" })), 2, STEPS), Some(fields(json!({ "title": "HERON" }))));
        assert_eq!(raise(fields(json!({ "title": "heron" })), 3, STEPS), Some(fields(json!({ "title": "heron" }))));
    }

    #[test]
    fn what_no_version_wrote_is_refused() {
        assert_eq!(raise(fields(json!({})), 1, STEPS), None);
        assert_eq!(raise(fields(json!({})), 0, STEPS), None);
        assert_eq!(raise(fields(json!({})), 5, STEPS), None);
    }
}
