use std::fs;
use std::path::Path;

use kube::ResourceExt;

#[test]
fn the_chart_has_the_current_definitions() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/chart/crds");
    for definition in nixsmith_k8s::definitions() {
        let name = definition.name_any();
        let written = fs::read_to_string(folder.join(format!("{name}.yaml"))).unwrap_or_default();
        assert!(
            written == serde_saphyr::to_string(&definition).unwrap(),
            "{name} is outdated, run: cargo run -p nixsmith-k8s --example write_definitions"
        );
    }
}
