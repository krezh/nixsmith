use super::OutputName;

/// How many names [`several`] needs at most.
pub const NAMES: usize = 3;

/// Such as `mars, venus and 3 more`. `names` has at least the first three of them.
pub fn several(names: &[impl AsRef<str>], total: usize) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [first, second, ..] if total > NAMES => {
            format!("{first}, {second} and {} more", total - 2)
        }
        [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        names => names.join(", "),
    }
}

/// Short names for the attributes of outputs. Those that would be the same say more.
pub fn output_names(attributes: &[String]) -> Vec<String> {
    let read: Vec<OutputName> = attributes.iter().map(|a| OutputName::read(a)).collect();
    let with_kind = |output: &OutputName| match output.short_kind() {
        "" => output.name.clone(),
        kind => format!("{} ({kind})", output.name),
    };
    let is_alone = |found: usize| found == 1;
    let names = read.iter().zip(attributes).map(|(output, attribute)| {
        let same_name = read.iter().filter(|other| other.name == output.name);
        let name = with_kind(output);
        if is_alone(same_name.count()) {
            output.name.clone()
        } else if is_alone(read.iter().filter(|other| with_kind(other) == name).count()) {
            name
        } else {
            attribute.clone()
        }
    });
    names.collect()
}

#[cfg(test)]
#[path = "names_test.rs"]
mod tests;
