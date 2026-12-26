//! Writes the resource definitions into the Helm chart.

use std::fs;
use std::path::Path;

use kube::ResourceExt;

fn main() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/chart/crds");
    fs::create_dir_all(&folder).unwrap();
    for definition in nixsmith_k8s::definitions() {
        let file = folder.join(format!("{}.yaml", definition.name_any()));
        fs::write(file, serde_saphyr::to_string(&definition).unwrap()).unwrap();
    }
}
