// Steam over its own routes (docs/spec/app-wrappers.md 13.2, 13.3): the
// client's local files, the Web API and steam:// links. No automation of
// the client of any kind (the Steam Subscriber Agreement, 4.C).

// ---- local files (the files port, slot steamRoot) ----

/// The games installed in the libraries the client knows, by app id. A
/// manifest or library entry that does not read is skipped with a note.
fn installedGames() {
    let root = path_slot("steamRoot");
    let paths = [];
    for e in files_list(root, "steamapps") {
        if !e.dir && e.name.starts_with("appmanifest_") && e.name.ends_with(".acf") {
            paths.push(`steamapps/${e.name}`);
        }
    }
    // A few host calls for thousands of games: the manifests in pages.
    let manifests = #{};
    let i = 0;
    while i < paths.len() {
        let texts = files_read_many(root, paths.extract(i, 500));
        for path in texts.keys() {
            let text = texts[path];
            if text == () {
                continue;
            }
            try {
                let app = field(vdf_parse(text), "AppState");
                let id = field(app, "appid");
                parse_int(id);
                manifests[id] = app;
            } catch (e) {
                log("warn", `skipped ${path}: ${why(e)}`);
            }
        }
        i += 500;
    }
    let games = [];
    let seen = #{};
    let folders = field(vdf_file("steamapps/libraryfolders.vdf"), "libraryfolders") ?? #{};
    for index in folders.keys() {
        let lib = folders[index];
        // An old client also keeps plain values here (ContentStatsID).
        if type_of(lib) != "map" {
            continue;
        }
        let label = field(lib, "label") ?? "";
        let library = label;
        if library == "" {
            library = field(lib, "path") ?? "";
        }
        let apps = field(lib, "apps") ?? #{};
        for id in apps.keys() {
            try {
                games.push(game(id, manifests[id], library, apps[id]));
                seen[id] = true;
            } catch (e) {
                log("warn", `skipped app ${id} of library ${index}: ${why(e)}`);
            }
        }
    }
    // A manifest libraryfolders.vdf does not list (an older client).
    for id in manifests.keys() {
        if !(id in seen) {
            games.push(game(id, manifests[id], "", ()));
        }
    }
    games.sort(|a, b| a.appId - b.appId);
    games
}

private fn why(e) {
    if type_of(e) == "map" && "message" in e {
        e.message
    } else {
        `${e}`
    }
}

private fn vdf_file(path) {
    vdf_parse(files_read(path_slot("steamRoot"), path))
}

/// A key of a VDF map; its case differs between client versions.
private fn field(map, key) {
    if key in map {
        return map[key];
    }
    let want = key.to_lower();
    for k in map.keys() {
        if k.to_lower() == want {
            return map[k];
        }
    }
    ()
}

private fn game(id, manifest, library, size) {
    let g = #{ appId: parse_int(id), name: (), library: library, state: "unknown", sizeOnDisk: 0, bytesDownloaded: (), bytesToDownload: () };
    if size != () {
        g.sizeOnDisk = parse_int(size);
    }
    if manifest != () {
        g.name = field(manifest, "name");
        g.state = state_of(parse_int(field(manifest, "StateFlags") ?? "0"));
        let on_disk = field(manifest, "SizeOnDisk");
        if on_disk != () {
            g.sizeOnDisk = parse_int(on_disk);
        }
        let done = field(manifest, "BytesDownloaded");
        if done != () {
            g.bytesDownloaded = parse_int(done);
        }
        let total = field(manifest, "BytesToDownload");
        if total != () {
            g.bytesToDownload = parse_int(total);
        }
    }
    g
}

/// The client's EAppState bits, as the interface's enum.
private fn state_of(flags) {
    // UpdateRunning, UpdateStarted, Preallocating, Downloading, Staging, Committing
    if (flags & (256 | 1024 | 524288 | 1048576 | 2097152 | 4194304)) != 0 {
        "updating"
    } else if (flags & 512) != 0 {
        "paused"
    } else if (flags & 2) != 0 {
        "updateRequired"
    } else if (flags & 4) != 0 {
        "installed"
    } else {
        "other"
    }
}

/// The account that signed in to this client last (config/loginusers.vdf).
private fn steam_id() {
    let users = field(vdf_file("config/loginusers.vdf"), "users") ?? #{};
    let ids = users.keys();
    ids.sort();
    for id in ids {
        let u = users[id];
        if type_of(u) == "map" && (field(u, "MostRecent") ?? "0") == "1" {
            return id;
        }
    }
    if ids.len() > 0 {
        return ids[0];
    }
    throw #{ kind: "not_found", message: "no account has signed in to this Steam client" };
}

// ---- the Web API (the net port, the secret steamApiKey) ----

private fn api_get(path, query) {
    query.key = secret("steamApiKey");
    query.format = "json";
    let r = net_get(#{ url: `https://api.steampowered.com/${path}`, query: query });
    if r.status != 200 {
        throw #{ kind: "net", message: `Steam answered ${r.status} for ${path}` };
    }
    json_parse(r.body)
}

private fn datetime(seconds) {
    if seconds == () || seconds <= 0 {
        return ();
    }
    unix_to_datetime(seconds)
}

/// The games the account owns, with play time.
fn ownedGames(includeFree) {
    let free = "0";
    if includeFree {
        free = "1";
    }
    let v = api_get("IPlayerService/GetOwnedGames/v1/", #{ steamid: steam_id(), include_appinfo: "1", include_played_free_games: free });
    let games = [];
    for g in v.response.games ?? [] {
        games.push(#{
            appId: g.appid,
            name: g.name ?? "",
            playtimeMinutes: g.playtime_forever ?? 0,
            playtimeTwoWeeksMinutes: g.playtime_2weeks,
            lastPlayed: datetime(g.rtime_last_played),
        });
    }
    games.sort(|a, b| a.appId - b.appId);
    games
}

/// The account's friends with their names.
fn friends() {
    let list = api_get("ISteamUser/GetFriendList/v0001/", #{ steamid: steam_id(), relationship: "friend" });
    let entries = [];
    if list.friendslist != () {
        entries = list.friendslist.friends ?? [];
    }
    let players = #{};
    let i = 0;
    while i < entries.len() {
        let ids = "";
        for f in entries.extract(i, 100) {
            if ids != "" {
                ids += ",";
            }
            ids += f.steamid;
        }
        let s = api_get("ISteamUser/GetPlayerSummaries/v0002/", #{ steamids: ids });
        for p in s.response.players ?? [] {
            players[p.steamid] = p;
        }
        i += 100;
    }
    let out = [];
    for f in entries {
        let p = players[f.steamid];
        let name = ();
        let url = ();
        if p != () {
            name = p.personaname;
            url = p.profileurl;
        }
        out.push(#{ steamId: f.steamid, name: name, profileUrl: url, friendSince: datetime(f.friend_since) });
    }
    out.sort(|a, b| if a.steamId < b.steamId { -1 } else if a.steamId > b.steamId { 1 } else { 0 });
    out
}

/// The games played in the last two weeks.
fn recentlyPlayed(count) {
    if count < 1 || count > 100 {
        throw #{ kind: "invalid_argument", message: "count is 1 to 100" };
    }
    let v = api_get("IPlayerService/GetRecentlyPlayedGames/v1/", #{ steamid: steam_id(), count: count });
    let games = [];
    for g in v.response.games ?? [] {
        games.push(#{ appId: g.appid, name: g.name ?? "", playtimeTwoWeeksMinutes: g.playtime_2weeks ?? 0, playtimeMinutes: g.playtime_forever ?? 0 });
    }
    games
}

// ---- steam:// links (the open port; effects) ----

/// Asks the client to install a game (it shows its own install dialog).
fn install(appId) {
    app_id(appId);
    open_url(`steam://install/${appId}`);
}

/// Asks the client to start a game.
fn launch(appId) {
    app_id(appId);
    open_url(`steam://rungameid/${appId}`);
}

private fn app_id(appId) {
    if appId <= 0 {
        throw #{ kind: "invalid_argument", message: "an app id is positive" };
    }
}
