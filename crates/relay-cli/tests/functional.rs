#[test]
fn workspace_smoke() {
    assert_cmd::cargo::cargo_bin_cmd!("relay")
        .arg("--help")
        .assert()
        .success();
}
