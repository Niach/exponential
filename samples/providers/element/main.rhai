// A READ-ONLY GUI wrapper for Element Desktop (Matrix chat). Written and
// recorded against a throwaway homeserver with test accounts and made-up
// messages (apps/desktop/crates/epilot-wrap/tests/rig/element); it never
// acts: no action exists in this round, so it reads what Element shows.
//
// What Element exposes (Chromium's tree, Element 1.12.37): the room list
// is a listbox whose rows are named "Open room <name>[ with <n> unread
// messages.]" and carry ARIA's setsize (the list is virtualised); the
// open room is in the window title ("Element [<unread>] | <room>"); a
// message is a list item of class mx_EventTile whose parts are the
// sender (mx_DisambiguatedProfile, on the first message of a run only),
// the body (mx_EventTile_body) and the time (mx_MessageTimestamp, shown
// by Element on some messages only).

// `s` as a whole number, or -1.
private fn number(s) {
    if s.len() == 0 { return -1; }
    for c in s.chars() {
        if c < '0' || c > '9' { return -1; }
    }
    parse_int(s)
}

// The window's title: "Element", "Element [2]", "Element [1] | Garden Club".
private fn title() {
    ui_find(locator("window")).name
}

// The open room's name from the title, or () on the home page.
private fn open_room(title) {
    let at = title.index_of(" | ");
    if at < 0 { return (); }
    title.sub_string(at + 3)
}

// The unread count Element puts in the title, or 0.
private fn title_unread(title) {
    let open = title.index_of("[");
    let close = title.index_of("]");
    if open < 0 || close < open { return 0; }
    let n = number(title.sub_string(open + 1, close - open - 1));
    if n < 0 { 0 } else { n }
}

fn status() {
    let t = title();
    // ui_exists does not wait: what is there now. Each ask reads the window
    // once, so the usual state is asked first; the room list's parent
    // before the list (a missing parent fails, it is not a "no").
    let state = if ui_exists(locator("left_panel")) && ui_exists(locator("room_list")) {
        "ready"
    } else if ui_exists(locator("sign_in")) {
        "needs_login"
    } else if ui_exists(locator("confirm_identity")) {
        "needs_verification"
    } else {
        "starting"
    };
    #{ state: state, room: open_room(t), unread: title_unread(t) }
}

// "Open room Garden Club with 3 unread messages." -> name and count; the
// name is checked against the row's own text parts.
private fn room_of(row) {
    let label = row.name;
    if label.starts_with("Open room ") { label = label.sub_string(10); }
    let name = label;
    let unread = 0;
    // The last " with " and what follows it.
    let at = -1;
    let from = 0;
    loop {
        let i = label.index_of(" with ", from);
        if i < 0 { break; }
        at = i;
        from = i + 1;
    }
    if at >= 0 {
        let rest = label.sub_string(at + 6);
        let space = rest.index_of(" ");
        if space > 0 {
            let n = number(rest.sub_string(0, space));
            if n >= 0 && rest.contains("unread") {
                name = label.sub_string(0, at);
                unread = n;
            }
        }
    }
    // A row that shows its parts must show the parsed name among them
    // (a room named "… with 2 unread messages." keeps its whole label).
    let parts = row.parts ?? [];
    let shown = parts.len() == 0;
    for part in parts {
        if part.text == name || part.name == name { shown = true; }
    }
    if !shown { name = label; unread = 0; }
    #{ name: name, unread: unread }
}

fn rooms() {
    let rows = ui_find(locator("rooms"));
    let out = [];
    let total = ();
    for row in rows {
        out.push(room_of(row));
        if row.setsize != () { total = row.setsize; }
    }
    // A virtualised list exposes only the rows it draws: complete only
    // when every row it says it has is there.
    #{ rooms: out, complete: total == () || total == out.len(), total: total ?? out.len() }
}

private fn has_class(node, class) {
    for c in node.classes ?? [] {
        if c == class { return true; }
    }
    false
}

fn messages(room, limit) {
    if limit < 1 || limit > 200 {
        throw #{ kind: "invalid_argument", message: "limit is 1 to 200" };
    }
    let open = open_room(title());
    if open != room {
        // Opening a room is an action, and this round has none.
        throw #{ kind: "not_found", message: `the room shown is ${open ?? "none"}, not ${room}; this read-only wrapper reads the room Element shows` };
    }
    // A search replaces the timeline with its results, which are not the
    // room's messages in order.
    if ui_exists(locator("search_results")) {
        throw #{ kind: "not_found", message: "Element shows search results, not the room's timeline" };
    }
    let all = [];
    let sender = ();
    let complete = false;
    // Only the room's own timeline: a thread or search panel has its own.
    for item in ui_find(locator("items")) {
        if has_class(item, "mx_NewRoomIntro") { complete = true; }
        if !has_class(item, "mx_EventTile") { continue; }
        let body = ();
        let time = ();
        let own_sender = ();
        // A reply quotes another message (its sender and body) inside an
        // mx_ReplyChain: nothing in there is this message's.
        let quote = ();
        for part in item.parts ?? [] {
            if quote != () && part.depth > quote { continue; }
            quote = ();
            if has_class(part, "mx_ReplyChain") { quote = part.depth; continue; }
            if body == () && has_class(part, "mx_EventTile_body") { body = part.text ?? part.name; }
            if time == () && has_class(part, "mx_MessageTimestamp") { time = part.text ?? part.name; }
            if own_sender == () && has_class(part, "mx_DisambiguatedProfile") { own_sender = part.text ?? part.name; }
        }
        if own_sender != () { sender = own_sender; }
        // Room events without a body (joins, invites) are no messages.
        if body == () { continue; }
        all.push(#{ sender: sender, text: body, time: time });
    }
    let start = if all.len() > limit { all.len() - limit } else { 0 };
    // `complete`: the room's start is in view, so nothing older exists
    // that Element has not drawn; otherwise older messages may be there.
    #{ room: room, messages: all.extract(start), complete: complete && start == 0 }
}
