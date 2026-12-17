// A read-only GUI wrapper for a THROWAWAY app: epilot-tree's test fixture
// (apps/desktop/crates/epilot-tree/tests/fixtures/tree_app.py, GTK3). It
// reads the fixture's table and its status label through the locators of
// package.json; it never acts (no action exists in this round).

fn entries() {
    let rows = [];
    for row in ui_table(locator("entries")) {
        rows.push(#{ title: row.Title, user: row.User });
    }
    rows
}

fn status() {
    ui_read(locator("status"))
}
