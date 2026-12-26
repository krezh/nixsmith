use serde_json::json;

use super::*;

fn groups(claims: Value) -> Option<Vec<String>> {
    let claims: ExtraClaims = serde_json::from_value(claims).unwrap();
    let groups = claims.groups("groups")?;
    Some(groups.into_iter().map(Into::into).collect())
}

#[test]
fn groups_are_a_list_or_one_name() {
    let list = groups(json!({"groups": ["ops", 42, "dev"], "roles": ["other"]}));
    assert_eq!(list.unwrap(), ["ops", "dev"]);
    assert_eq!(groups(json!({"groups": "ops"})).unwrap(), ["ops"]);
    assert_eq!(groups(json!({"groups": []})).unwrap(), [""; 0]);
}

#[test]
fn missing_groups_are_not_the_same_as_none() {
    assert_eq!(groups(json!({"roles": ["ops"]})), None);
    assert_eq!(groups(json!({"groups": null})), None);
}
