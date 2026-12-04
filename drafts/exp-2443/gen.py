#!/usr/bin/env python3
"""#EXP-2443 draft: the new Waiting on UI as genUI trees (existing catalog components only).
Writes trees/<name>.json (nested nodes) and specimens.json (eval-specimens shape for the natives)."""
import json, os, sys
OUT = os.path.dirname(os.path.abspath(__file__))
n = 0
def nid(p):
    global n; n += 1; return f"{p}_{n}"
def node(component, props=None, children=None, slots=None, style=None, id=None):
    d = {"id": id or nid(component.lower()), "component": component}
    if props: d["props"] = props
    if style: d["style"] = style
    if children: d["children"] = children
    if slots: d["slots"] = slots
    return d

def more_menu(kind, open_label):
    items = [{"label": open_label, "value": "open", "icon": "external-link"}, {"kind": "separator", "label": "", "value": "sep"}, {"label": "Stop waiting", "value": "stop", "icon": "bell-off"}]
    return node("Menu", {"label": "More", "items": items}, [node("Button", {"icon": "ellipsis", "variant": "ghost", "size": "icon-xs", "label": ""})])

OPEN = {"session": "Open session", "pr": "Open pull request", "issue": "Open issue", "at": None}
def wait_row(kind, icon, title, subtitle, meta, ident=None, compact=False):
    props = {"title": title, "subtitle": subtitle, "meta": meta, "icon": icon, "pressable": kind != "at", "chevron": "none"}
    if ident: props["identifier"] = ident
    if compact: props["density"] = "compact"; props.pop("meta")
    trailing = more_menu(kind, OPEN[kind]) if OPEN[kind] else node("Menu", {"label": "More", "items": [{"label": "Stop waiting", "value": "stop", "icon": "bell-off"}]}, [node("Button", {"icon": "ellipsis", "variant": "ghost", "size": "icon-xs", "label": ""})])
    return node("Row", props, slots={"trailing": trailing})

SESSIONS = [
    ("session", "coding-needs-input", "Room entities from rows.json", "Needs input · asked 4 min ago", "12m", "EXP-2430"),
    ("session", "coding-running", "CI run page: job list", "Working · 6 min", "40m", "EXP-2439"),
    ("session", "circle-pause", "AudioPlayer plays one at a time", "Idle · 2 h", "3h", "FEED-346"),
]
PRS = [
    ("pr", "ci-running", "Generate Android's Room entities", "CI running · wakes when it settles", "8m", "#4005"),
    ("pr", "pr-open", "@exp/ui sideEffects", "In review · wakes on merge or close", "1h", "#4006"),
]
ISSUES = [("issue", "status-in-review", "Inbox filters", "In review · wakes on Done", "2h", "EXP-2401")]
TIMES = [("at", "clock", "16:30", "Wakes in 25 min", "1h", None)]

def section(title, rows, compact=False, **extra):
    props = {"title": title, "count": len(rows) if "count" not in extra else extra.pop("count")}
    props.update(extra)
    return node("Section", props, [wait_row(*r, compact=compact) for r in rows])

def header(count, compact=False):
    # The sheet's pinned header (dock.rs sheet_chrome): icon, label, count, close.
    return node("Stack", {"direction": "horizontal", "gap": "sm", "align": "center"}, [
        node("Icon", {"name": "ui-clock", "size": "sm", "tone": "neutral"}),
        node("Text", {"text": "Waiting on", "variant": "label"}),
        node("Text", {"text": str(count), "variant": "muted"}, style={"flexGrow": 1}),
        node("Button", {"icon": "x", "variant": "ghost", "size": "icon-xs", "label": ""}),
    ], style={"paddingHorizontal": "$spacing.lg", "paddingTop": "$spacing.md", "paddingBottom": "$spacing.sm"})

SHEET_FACE = {"display": "flex", "flexDirection": "column", "backgroundColor": "$color.card", "borderWidth": 1, "borderColor": "$color.border",
              "borderTopLeftRadius": 24, "borderTopRightRadius": 24, "overflow": "hidden"}

def footer(label):
    return node("Stack", {"direction": "horizontal", "justify": "end"}, [node("Button", {"label": label, "variant": "ghost", "size": "sm", "icon": "bell-off"})],
                style={"paddingHorizontal": "$spacing.lg", "paddingVertical": "$spacing.sm", "borderTopWidth": 1, "borderColor": "$color.border"})

def sheet(compact=False, width=None):
    body = node("Box", None, [
        section("Sessions", SESSIONS, compact),
        section("Pull requests", PRS, compact),
        section("Issues", ISSUES, compact),
        section("Times", TIMES, compact),
    ], style={"display": "flex", "flexDirection": "column", "gap": "$spacing.sm", "paddingHorizontal": "$spacing.sm", "paddingBottom": "$spacing.sm"})
    face = dict(SHEET_FACE)
    if width: face["maxWidth"] = width; face["width"] = "100%"; face["marginHorizontal"] = "auto"
    return node("Box", None, [header(7), body, footer("Stop waiting on idle (1)")], style=face)

def strip(width=None):
    st = {"display": "flex", "flexDirection": "column", "gap": "$spacing.sm"}
    if width: st.update({"maxWidth": width, "width": "100%", "marginHorizontal": "auto"})
    return node("Box", None, [
        node("DockCard", {"label": "Waiting on", "caption": "3 sessions · 2 PRs · 1 issue · 1 time", "title": "EXP-2430 needs input", "meta": "7", "icon": "ui-clock", "tone": "neutral"}),
        node("Composer", {"placeholder": "Message Assistant"}),
    ], style=st)

def transcript(width=None):
    st = {"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "flexGrow": 1, "justifyContent": "flex-end", "paddingBottom": "$spacing.md"}
    if width: st.update({"maxWidth": width, "width": "100%", "marginHorizontal": "auto"})
    return node("Box", None, [
        node("MessageBubble", {"text": "Start EXP-2430 and EXP-2439 and tell me when CI on #4005 is done.", "side": "out", "time": "14:02"}),
        node("Markdown", {"text": "Started **EXP-2430** and **EXP-2439** on mint. I'm waiting on both sessions, CI on #4005, EXP-2401 reaching Done, and I'll check back at 16:30."}),
    ], style=st)

def ground(children, pad=True):
    return node("Box", None, children, id="root", style={"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "minHeight": "100%", "backgroundColor": "$color.background", "padding": "$spacing.lg" if pad else 0})

def screen_strip(width=None):
    return ground([transcript(width), strip(width)])

def screen_sheet(width=None):
    # The scrim over the dimmed chat, the sheet on the bottom edge.
    return node("Box", None, [
        node("Box", None, [transcript(width)], style={"display": "flex", "flexDirection": "column", "flexGrow": 1, "opacity": 0.35, "padding": "$spacing.lg"}),
        sheet(width=width),
    ], id="root", style={"display": "flex", "flexDirection": "column", "minHeight": "100%", "backgroundColor": "$color.background", "justifyContent": "flex-end"})

def screen_many(width=None):
    sessions = [
        ("session", "coding-needs-input", "Room entities from rows.json", "Needs input · asked 4 min ago", "12m", "EXP-2430"),
        ("session", "coding-needs-input", "Deploy staging web image", "Needs input · asked 1 h ago", "2h", "EXP-2412"),
        ("session", "coding-running", "CI run page: job list", "Working · 6 min", "40m", "EXP-2439"),
        ("session", "coding-running", "Destructive alert token ×4", "Working · 1 min", "35m", "EXP-2440"),
        ("session", "circle-pause", "AudioPlayer plays one at a time", "Idle · 2 h", "3h", "FEED-346"),
    ]
    body = node("Box", None, [
        node("Input", {"label": "Search", "name": "q", "type": "search", "placeholder": "Search 47 waits", "variant": "box", "size": "sm"}),
        node("Section", {"title": "Sessions", "count": 41, "collapsible": True, "open": True, "actionLabel": "Stop idle (23)"},
             [wait_row(*r) for r in sessions] + [node("Row", {"title": "Show 36 more", "chevron": "down", "pressable": True, "density": "compact"})]),
        node("Section", {"title": "Pull requests", "count": 4, "collapsible": True, "open": False}),
        node("Section", {"title": "Times", "count": 2, "collapsible": True, "open": False}),
    ], style={"display": "flex", "flexDirection": "column", "gap": "$spacing.sm", "paddingHorizontal": "$spacing.sm", "paddingBottom": "$spacing.sm"})
    face = dict(SHEET_FACE)
    if width: face.update({"maxWidth": width, "width": "100%", "marginHorizontal": "auto"})
    sh = node("Box", None, [header(47), body], style=face)
    return node("Box", None, [
        node("Box", None, [
            node("DockCard", {"label": "Waiting on", "caption": "41 sessions · 4 PRs · 2 times", "title": "2 need input · EXP-2430 Room entities", "meta": "47", "icon": "ui-clock", "tone": "neutral"}),
        ], style={"display": "flex", "flexDirection": "column", "flexGrow": 1, "justifyContent": "flex-end", "opacity": 0.35, "padding": "$spacing.lg", **({"maxWidth": width, "width": "100%", "marginHorizontal": "auto"} if width else {})}),
        sh,
    ], id="root", style={"display": "flex", "flexDirection": "column", "minHeight": "100%", "backgroundColor": "$color.background", "justifyContent": "flex-end"})

def screen_floating():
    # Desktop: the floating Assistant widget over the page; the sheet INSIDE its body (#EXP-2443 fix).
    widget_header = node("Stack", {"direction": "horizontal", "gap": "sm", "align": "center"}, [
        node("Button", {"icon": "ui-maximize", "variant": "ghost", "size": "icon-xs", "label": ""}),
        node("Icon", {"name": "brand-exponential", "size": "sm"}),
        node("Text", {"text": "Assistant", "variant": "label"}, style={"flexGrow": 1}),
        node("Button", {"icon": "ui-minimize", "variant": "ghost", "size": "icon-xs", "label": ""}),
    ], style={"height": 40, "paddingHorizontal": "$spacing.sm", "borderBottomWidth": 1, "borderColor": "$color.border"})
    compact_sheet = node("Box", None, [
        header(7),
        node("Box", None, [section("Sessions", SESSIONS, True), section("Pull requests", PRS[:1], True, count=2), section("Times", TIMES, True)],
             style={"display": "flex", "flexDirection": "column", "gap": "$spacing.xs", "paddingHorizontal": "$spacing.xs", "paddingBottom": "$spacing.xs"}),
    ], style={**SHEET_FACE, "borderTopLeftRadius": 16, "borderTopRightRadius": 16, "borderBottomWidth": 0})
    body = node("Box", None, [
        node("Box", None, [node("Markdown", {"text": "Started **EXP-2430** and **EXP-2439**; waiting on both, CI on #4005 and 16:30."})],
             style={"flexGrow": 1, "opacity": 0.35, "padding": "$spacing.md"}),
        compact_sheet,
    ], style={"display": "flex", "flexDirection": "column", "flexGrow": 1, "justifyContent": "flex-end"})
    widget = node("Box", None, [widget_header, body], style={"display": "flex", "flexDirection": "column", "width": 400, "height": 600, "borderRadius": 16, "borderWidth": 1, "borderColor": "$color.border", "backgroundColor": "$color.background", "overflow": "hidden", "boxShadow": "0 12px 32px -12px rgba(0,0,0,0.45)"})
    page = node("Box", None, [
        node("Heading", {"text": "My issues", "level": "h2"}),
        node("Row", {"title": "Inbox filters", "identifier": "EXP-2401", "meta": "In review"}),
        node("Row", {"title": "CI run page: job list", "identifier": "EXP-2439", "meta": "In progress"}),
    ], style={"display": "flex", "flexDirection": "column", "gap": "$spacing.sm", "flexGrow": 1, "opacity": 0.6})
    return node("Box", None, [page, node("Stack", {"direction": "vertical", "align": "end", "gap": "sm"}, [widget, node("Box", None, None, style={"width": 56, "height": 56, "borderRadius": "$radius.full", "backgroundColor": "$color.foreground"})])],
                id="root", style={"display": "flex", "flexDirection": "row", "gap": "$spacing.lg", "padding": "$spacing.lg", "minHeight": "100%", "backgroundColor": "$color.background", "alignItems": "flex-end"})

def screen_menu(width=None):
    # A row's … menu open (Open session · Stop waiting); phones: the same items as an action sheet.
    r = wait_row(*SESSIONS[2])
    menu = r["slots"]["trailing"]; menu["props"]["open"] = True
    return node("Box", None, [
        node("Box", None, [header(7), node("Box", None, [node("Section", {"title": "Sessions", "count": 3}, [wait_row(*SESSIONS[0]), wait_row(*SESSIONS[1]), r])], style={"paddingHorizontal": "$spacing.sm", "paddingBottom": "$spacing.xl"})],
             style={**SHEET_FACE, **({"maxWidth": width, "width": "100%", "marginHorizontal": "auto"} if width else {})}),
    ], id="root", style={"display": "flex", "flexDirection": "column", "minHeight": "100%", "backgroundColor": "$color.background", "justifyContent": "flex-end"})

SCREENS = {
    "strip": screen_strip, "sheet": screen_sheet, "many": screen_many, "menu": screen_menu,
}
os.makedirs(f"{OUT}/trees", exist_ok=True)
specimens = []
for name, fn in SCREENS.items():
    for variant, width in (("wide", 720), ("phone", None)):
        tree = fn(width)
        json.dump(tree, open(f"{OUT}/trees/{name}-{variant}.json", "w"))
        if variant == "phone":
            mob = json.loads(json.dumps(tree)); mob.setdefault("style", {})["height"] = 956; mob["style"].pop("minHeight", None)
            json.dump(mob, open(f"{OUT}/trees/{name}-mobile.json", "w"))
            specimens.append({"id": f"exponential-ui-eval-waits-{name}", "corpusId": f"waits-{name}", "title": f"Waits draft: {name}", "node": tree, "data": {}})
fl = screen_floating()
json.dump(fl, open(f"{OUT}/trees/floating.json", "w"))
flw = json.loads(json.dumps(fl)); flw["style"]["height"] = 800; flw["style"].pop("minHeight", None)
json.dump(flw, open(f"{OUT}/trees/floating-web.json", "w"))
for name in ("strip","sheet","many","menu"):
    t = json.load(open(f"{OUT}/trees/{name}-wide.json")); t.setdefault("style", {})["height"] = 800; t["style"].pop("minHeight", None)
    json.dump(t, open(f"{OUT}/trees/{name}-web.json", "w"))
specimens.append({"id": "exponential-ui-eval-waits-floating", "corpusId": "waits-floating", "title": "Waits draft: floating", "node": fl, "data": {}})
# Desktop gets the wide sheet too.
specimens.append({"id": "exponential-ui-eval-waits-sheet-wide", "corpusId": "waits-sheet-wide", "title": "Waits draft: sheet (wide)", "node": screen_sheet(720), "data": {}})
json.dump(specimens, open(f"{OUT}/specimens.json", "w"), indent=1)
print("ok", len(specimens))
