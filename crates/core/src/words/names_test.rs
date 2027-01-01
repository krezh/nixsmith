use super::*;

#[test]
fn only_the_first_of_many_are_named() {
    assert_eq!(several(&["a"], 1), "a");
    assert_eq!(several(&["a", "b"], 2), "a and b");
    assert_eq!(several(&["a", "b", "c"], 3), "a, b and c");
    assert_eq!(several(&["a", "b", "c"], 12), "a, b and 10 more");
}

#[test]
fn outputs_with_the_same_name_say_more() {
    let names = |attributes: &[&str]| {
        let attributes: Vec<String> = attributes.iter().map(|a| (*a).into()).collect();
        output_names(&attributes)
    };
    let different = ["nixosConfigurations.mars", "packages.x86_64-linux.hello"];
    assert_eq!(names(&different), ["mars", "hello"]);
    let kinds = ["packages.x86_64-linux.hello", "checks.x86_64-linux.hello"];
    assert_eq!(names(&kinds), ["hello", "hello (check)"]);
    let systems = [
        "packages.x86_64-linux.hello",
        "packages.aarch64-linux.hello",
    ];
    assert_eq!(names(&systems), systems);
}
