use std::collections::HashSet;
use std::fs;

use mavlink_bindgen::{XmlDefinitions, generate};
use tempfile::TempDir;

#[test]
fn selected_dialect_tracks_only_its_transitive_xml_dependencies() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let common = dir.join("common.xml");
    let standard = dir.join("standard.xml");
    let minimal = dir.join("minimal.xml");
    fs::write(
        &common,
        "<mavlink><include>standard.xml</include></mavlink>",
    )
    .unwrap();
    fs::write(
        &standard,
        "<mavlink><include>minimal.xml</include></mavlink>",
    )
    .unwrap();
    fs::write(&minimal, "<mavlink></mavlink>").unwrap();
    fs::write(dir.join("unrelated.xml"), "<mavlink></mavlink>").unwrap();

    let result = generate(XmlDefinitions::Files(vec![&common]), dir).unwrap();

    assert_eq!(result.bindings.len(), 1);
    assert_eq!(
        result.bindings[0].xml_dependencies,
        HashSet::from([common, standard, minimal])
    );
}
