/// How an output is shown, such as `checks.x86_64-linux.treefmt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputName {
    pub name: String,
    pub kind: &'static str,
    pub system: Option<String>,
}

impl OutputName {
    pub fn read(attribute: &str) -> Self {
        let parts = split(attribute);
        let kind = match parts.first().map(String::as_str) {
            Some("packages") => "Package",
            Some("checks") => "Check",
            Some("devShells") => "Dev shell",
            Some("nixosConfigurations") => "NixOS system",
            _ => "",
        };
        let (system, name) = match parts.as_slice() {
            [first, name @ ..] if first == "nixosConfigurations" => (None, name),
            [_, system, name @ ..] if !kind.is_empty() => (Some(system.clone()), name),
            all => (None, all),
        };
        let name = match name {
            [] => attribute.into(),
            name => name.join("."),
        };
        Self { name, kind, system }
    }

    /// Next to outputs that are built, where most are packages.
    pub fn short_kind(&self) -> &'static str {
        match self.kind {
            "Check" => "check",
            "Dev shell" => "dev shell",
            "NixOS system" => "system",
            _ => "",
        }
    }
}

/// Names with dots in them are in quotes.
fn split(attribute: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let (mut in_quotes, mut is_escaped) = (false, false);
    for letter in attribute.chars() {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' if in_quotes => {
                is_escaped = true;
                continue;
            }
            '"' => {
                in_quotes = !in_quotes;
                continue;
            }
            '.' if !in_quotes => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(letter);
        }
    }
    parts
}

#[cfg(test)]
#[path = "output_name_test.rs"]
mod tests;
