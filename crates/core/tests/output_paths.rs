//! Checks output paths of `.drv` files that Nix made. `data/derivations.nix` is their source.

use std::collections::{BTreeMap, HashMap};

use nixsmith_core::{Derivation, InputHash, OutputPathError, StorePath};

type Hashes = HashMap<StorePath, InputHash>;

/// The files by name, such as `program.drv`.
fn files() -> BTreeMap<String, (StorePath, Vec<u8>)> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|extension| extension == "drv") {
            let name = file.file_name().unwrap().to_str().unwrap();
            let path: StorePath = name.parse().unwrap();
            let contents = std::fs::read(&file).unwrap();
            files.insert(path.name().into(), (path, contents));
        }
    }
    files
}

fn check(
    (path, contents): &(StorePath, Vec<u8>),
    hashes: &Hashes,
) -> Result<InputHash, OutputPathError> {
    let derivation = Derivation::read(path, contents).unwrap();
    derivation.check_outputs(path, contents, |input| hashes.get(input).copied())
}

/// The hashes of everything that the program needs.
fn inputs() -> Hashes {
    let mut hashes = Hashes::new();
    for (name, file) in files() {
        if name != "program.drv" {
            hashes.insert(file.0.clone(), check(&file, &hashes).unwrap());
        }
    }
    hashes
}

#[test]
fn the_paths_are_the_ones_nix_calculates() {
    let hashes = inputs();
    assert_eq!(hashes.len(), 4);
    assert_eq!(hashes.values().filter(|hash| hash.is_fixed).count(), 3);
    check(&files()["program.drv"], &hashes).unwrap();
}

#[test]
fn an_unknown_input_is_named() {
    let mut hashes = inputs();
    let library = files()["library.drv"].0.clone();
    hashes.remove(&library);
    let error = check(&files()["program.drv"], &hashes).unwrap_err();
    assert_eq!(error, OutputPathError::UnknownInput(library));
}

#[test]
fn another_input_changes_the_paths() {
    let mut hashes = inputs();
    for hash in hashes.values_mut() {
        hash.hash.0[0] ^= 1;
    }
    let error = check(&files()["program.drv"], &hashes).unwrap_err();
    assert!(matches!(error, OutputPathError::Wrong { .. }), "{error}");
}

#[test]
fn the_path_of_another_package_cannot_be_claimed() {
    let victim = "0c0sl0qhy40dqmkvb0hl6hb8kv8dl0xb";
    for name in [
        "library.drv",
        "flat-sha256.drv",
        "recursive-sha256.drv",
        "recursive-sha1.drv",
    ] {
        let (path, contents) = files()[name].clone();
        let own = Derivation::read(&path, &contents).unwrap().outputs["out"]
            .path
            .clone();
        let text = String::from_utf8(contents).unwrap();
        let text = text.replace(&own.as_str()[..32], victim);
        // The .drv file gets the path that belongs to its new contents, as a real one would.
        let references = Vec::new();
        let error = nixsmith_core::check_text(&path, text.as_bytes(), &references).unwrap_err();
        let nixsmith_core::ContentAddressError::WrongPath(path) = error else {
            panic!("{error}");
        };
        let forged = (path.parse().unwrap(), text.into_bytes());
        let error = check(&forged, &Hashes::new()).unwrap_err();
        assert!(
            matches!(error, OutputPathError::Wrong { .. }),
            "{name}: {error}"
        );
    }
}
