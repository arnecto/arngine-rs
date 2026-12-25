//! `docs/SCRIPT_API.md` is what the list of calls says.

use std::path::Path;

#[test]
fn the_reference_page_is_up_to_date() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/SCRIPT_API.md");
    let page = script::reference();
    if std::env::var_os("UPDATE_SCRIPT_API").is_some() {
        std::fs::write(&path, &page).expect("the page can be written");
    }
    let written = std::fs::read_to_string(&path).expect("docs/SCRIPT_API.md is there");
    assert!(
        written == page,
        "docs/SCRIPT_API.md is out of date: run the tests of `script` with UPDATE_SCRIPT_API=1"
    );
}
