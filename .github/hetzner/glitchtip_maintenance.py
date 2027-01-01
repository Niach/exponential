"""#ERR-15 / #EXP-2147: GlitchTip debug-file housekeeping on hetzner-1.

Mounted into the GlitchTip worker as /ops/glitchtip_maintenance.py (a Coolify
file storage) and run by the service's Coolify scheduled tasks:

  python /ops/glitchtip_maintenance.py chunks              # hourly
  python /ops/glitchtip_maintenance.py retention --apply   # daily

Without --apply `retention` only lists what it would delete; `chunks
--dry-run` likewise.

chunks: the 32 MiB upload chunks of an assembled multi-chunk file are
FileBlobs no File points at. GlitchTip's own maintenance deletes those only
after 24 h, which doubled each release's footprint for a day; this deletes
them after an hour (no sentry-cli run sits an hour between its chunk upload
and its assemble call). It is also what frees the bytes of the files
`retention` dropped.

retention, by count (#EXP-2147; since 2026-12-02; 2 instead of 3 since
2026-12-22, #EXP-2920): per platform (desktop, CLI, iOS,
Android, eDE) a debug file is kept while it belongs to one of the platform's
last GLITCHTIP_DIF_KEEP releases (default 2), to the version /api/version
advertises as `latest` (what most people run: a tag is ahead of it while its
build, or Apple's review, is still running), or to its floor release: the
oldest release at or above CLIENT_MIN_VERSION (GET /api/version, public),
the oldest build a client may still run. Everything between goes, and
(#ERR-40, since 2026-12-09) everything below the floor release, even one of
the last releases: every floor raise prunes what falls below it. eDE has
no floor of its own: its floor release is the oldest ede-v* whose desktop
component (apps/desktop/Cargo.toml at the tag) meets the desktop floor.
GlitchTip stores no version with a debug file, so a file belongs to the
newest release tag at its upload (a tag's upload always comes after the
tag; one within 3 h of a kept release's tag counts as that release too, as
builds overlap). sentry-cli does not upload a file again whose build-id did
not change, so the newest GLITCHTIP_DIF_KEEP of a family (file name, arch,
format) at or above the floor also stay whatever their age, and so does the
newest file of a family with no upload since the floor release. Kept too:
every file whose platform or version is unknown, and everything younger than VERSION_MIN_AGE. The WHOLE run refuses,
deleting nothing, when a floor is missing or no version, a platform has
fewer releases than it keeps, or a platform would lose all its files.
"""

import asyncio
import json
import os
import re
import sys
import urllib.error
import urllib.request
from collections import defaultdict
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone

CHUNK_GRACE = timedelta(hours=1)
VERSION_MIN_AGE = timedelta(hours=6)
# A release's build uploads within this long of its tag.
UPLOAD_WINDOW = timedelta(hours=3)
KEEP_RELEASES = int(os.environ.get("GLITCHTIP_DIF_KEEP", "2"))
HASH_SUFFIX = re.compile(r"-[0-9a-f]{16}$")

REPO_API = "https://api.github.com/repos/Niach/exponential"
VERSION_URL = os.environ.get("GLITCHTIP_VERSION_URL", "https://app.exponential.at/api/version")
TAG_CACHE_KEY = "exp-glitchtip-maintenance-release-tags"
VERSION_PLATFORMS = ("desktop", "cli", "ios", "android")
TAG_PLATFORMS = VERSION_PLATFORMS + ("ede",)
# eDE's desktop component: the workspace version of apps/desktop at an ede-v* tag.
RAW_CARGO = "https://raw.githubusercontent.com/Niach/exponential/ede-v{}/apps/desktop/Cargo.toml"
# The iOS app is the one platform without GitHub releases: its tags are dated
# one by one (the API allows 60 unauthenticated calls an hour).
IOS_TAGS = 20
# The binaries of the GlitchTip project `desktop`, which the CLI shares.
DESKTOP_FILES = {"exp-desktop": "desktop", "exp_desktop": "desktop", "exponential": "cli"}


@dataclass(frozen=True)
class Symbol:
    id: object
    project: str
    name: str
    family: tuple
    created: datetime
    size: int


def parse_version(text):
    """`0.14.183` as a tuple, None when it is not exactly three numbers."""
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", (text or "").strip())
    return tuple(int(part) for part in match.groups()) if match else None


def platform_of(symbol):
    """The version platform a file belongs to, None = not ours to judge."""
    if symbol.project in ("ios", "android", "ede"):
        return symbol.project
    if symbol.project == "desktop":
        base = HASH_SUFFIX.sub("", re.sub(r"\.(pdb|exe|debug)$", "", symbol.name.rsplit("/", 1)[-1].rsplit("\\", 1)[-1]))
        return DESKTOP_FILES.get(base)
    return None


class Refused(Exception):
    pass


def floor_release(floor, versions):
    """The oldest release at or above the floor: the oldest build a client may
    run. A floor above every known release (the tag cache lags a new tag) =
    the newest known release, whose uploads the newer one's count as."""
    return min((version for version in versions if version >= floor), default=max(versions, default=None))


def select_by_version(symbols, floors, tags, now, keep_releases=KEEP_RELEASES, live=None):
    """The symbols to delete, [(Symbol, version)]. Pure; raises Refused.

    floors and live (the advertised versions): {platform: "0.14.140"}; tags: {platform: [("0.14.140", datetime)]}."""
    drop = []
    by_platform = defaultdict(list)
    for symbol in symbols:
        platform = platform_of(symbol)
        if platform:
            by_platform[platform].append(symbol)
    for platform, files in sorted(by_platform.items()):
        floor = parse_version(floors.get(platform))
        if floor is None:
            raise Refused(f"{platform} has no usable CLIENT_MIN_VERSION floor ({floors.get(platform)!r})")
        releases = sorted((at, parse_version(version)) for version, at in tags.get(platform, []) if parse_version(version))
        versions = {version for _, version in releases}
        kept = set(sorted(versions, reverse=True)[:keep_releases])
        if not releases or len(kept) < keep_releases:
            raise Refused(f"{platform} has fewer than {keep_releases} known releases")
        # #ERR-40: nothing below the floor release stays, not even one of the
        # last releases: a build below the floor gets HTTP 426 and sends no crashes.
        lowest = floor_release(floor, versions)
        kept |= {parse_version((live or {}).get(platform))} & versions
        kept = {version for version in kept if version >= lowest} | {lowest}

        def version_of(symbol):
            # The highest version, not the latest date: a tag cut on an older
            # commit must not make a file look older than it is.
            return max((v for at, v in releases if at <= symbol.created), default=None)

        families = defaultdict(list)
        for symbol in files:
            families[symbol.family].append(symbol)
        newest = {
            symbol.id
            for family in families.values()
            for symbol in sorted(family, key=lambda s: s.created, reverse=True)[:keep_releases]
        }
        # sentry-cli does not upload a build-id again: a family with no upload
        # since the floor release still serves it with its newest older file.
        unchanged = {
            max(family, key=lambda s: s.created).id
            for family in families.values()
            if not any((version_of(symbol) or ()) >= lowest for symbol in family)
        }
        gone = []
        for symbol in files:
            version = version_of(symbol)
            if version is None or version in kept:
                continue
            # Builds overlap: an upload that soon after a kept release's tag
            # may be that release's, not the newer tag's.
            if any(v in kept for at, v in releases if symbol.created - UPLOAD_WINDOW <= at <= symbol.created):
                continue
            if symbol.created > now - VERSION_MIN_AGE or symbol.id in unchanged:
                continue
            if version >= lowest and symbol.id in newest:
                continue
            gone.append((symbol, version))
        if gone and len(gone) == len(files):
            raise Refused(f"every file of {platform} would go")
        drop += gone
    return drop


def ede_floor(desktop_floor, ede_versions, component):
    """eDE's floor: the oldest ede release whose desktop component meets the
    desktop floor, as a version string (None = no floor). component(version)
    -> the desktop version string at that tag. Newest first, stopping at the
    first one below: components only grow."""
    floor = parse_version(desktop_floor)
    if floor is None:
        return None
    found = None
    for version in sorted(filter(parse_version, set(ede_versions)), key=parse_version, reverse=True):
        desktop = parse_version(component(version))
        if desktop is None or desktop < floor:
            break
        found = version
    # None meets it (every eDE is below the desktop floor): the newest, which
    # the last releases keep anyway.
    return found or max(filter(parse_version, ede_versions), key=parse_version, default=None)


def get_json(url):
    headers = {"user-agent": "glitchtip-maintenance"}
    # Optional: a read-only token lifts GitHub's limit from 60 to 5,000 calls an hour.
    if url.startswith(REPO_API) and os.environ.get("GITHUB_TOKEN"):
        headers["authorization"] = f"Bearer {os.environ['GITHUB_TOKEN']}"
    request = urllib.request.Request(url, headers=headers)
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def fetch_floors(tags):
    """(floors, live): the floor and the advertised version per platform."""
    payload = get_json(VERSION_URL)
    live = {platform: (payload.get(platform) or {}).get("latest") for platform in VERSION_PLATFORMS}
    floors = {platform: (payload.get(platform) or {}).get("min") for platform in VERSION_PLATFORMS}
    floors["ede"] = ede_floor(floors["desktop"], [version for version, _ in tags.get("ede", [])], desktop_component)
    return floors, live


def desktop_component(ede_version):
    request = urllib.request.Request(RAW_CARGO.format(ede_version), headers={"user-agent": "glitchtip-maintenance"})
    with urllib.request.urlopen(request, timeout=30) as response:
        text = response.read().decode()
    match = re.search(r'\[workspace\.package\][^\[]*?\nversion\s*=\s*"([^"]+)"', text)
    return match.group(1) if match else None


def fetch_tags(known):
    """{tag: ISO date} of every release tag: `known` (the cache) + what GitHub
    has that it lacks. A tag's date never changes, so a run asks only for the
    newest page of releases and the undated iOS tags: ~3 calls instead of ~24
    (the host's unauthenticated 60 an hour ran out on 2026-12-02 and refused
    every run). GitHub failing = the cache alone, which only keeps MORE (an
    unknown newer tag makes its uploads count as the newest known release);
    no cache either = Refused."""
    found = dict(known)
    try:
        for page in range(1, 6):
            batch = get_json(f"{REPO_API}/releases?per_page=100&page={page}")
            new = 0
            for release in batch:
                platform = release["tag_name"].partition("-v")[0]
                if platform in TAG_PLATFORMS and not release["draft"] and release["tag_name"] not in found:
                    found[release["tag_name"]] = release["created_at"]
                    new += 1
            if len(batch) < 100 or (known and new == 0):
                break
        refs = [ref["ref"].removeprefix("refs/tags/") for ref in get_json(f"{REPO_API}/git/matching-refs/tags/ios-v")]
        ios = sorted((tag for tag in refs if parse_version(tag.removeprefix("ios-v"))), key=lambda tag: parse_version(tag.removeprefix("ios-v")))
        for tag in ios[-IOS_TAGS:]:
            if tag not in found:
                found[tag] = get_json(f"{REPO_API}/commits/{tag}")["commit"]["committer"]["date"]
    except (urllib.error.URLError, OSError, ValueError, KeyError) as error:
        if not known:
            raise Refused(f"GitHub's release list failed ({error}) and no tags are cached")
        print(f"warning: GitHub's release list failed ({error}): the {len(known)} cached tags only")
    return found


def tags_by_platform(dated):
    """{tag: ISO date} -> {platform: [(version, datetime)]}."""
    tags = defaultdict(list)
    for tag, date in dated.items():
        platform, _, version = tag.partition("-v")
        if platform in TAG_PLATFORMS:
            tags[platform].append((version, datetime.fromisoformat(date.replace("Z", "+00:00"))))
    return tags


def gib(n):
    return f"{(n or 0) / 2**30:.2f} GiB"


def setup():
    sys.path.insert(0, "/code")
    os.environ.setdefault("DJANGO_SETTINGS_MODULE", "glitchtip.settings")
    import django

    django.setup()


def family(dif):
    data = dif.data or {}
    if data.get("symbol_type") == "proguard":
        return (dif.project_id, "proguard")
    code_id = data.get("code_id") or ""
    fmt = {40: "elf", 32: "macho"}.get(len(code_id), "other")
    return (dif.project_id, HASH_SUFFIX.sub("", dif.name), data.get("arch"), fmt)


def chunks(dry_run):
    from django.db.models import Exists, OuterRef, Sum
    from apps.files.maintenance import _delete_file_blobs
    from apps.files.models import File, FileBlob

    orphans = FileBlob.objects.filter(created__lt=datetime.now(timezone.utc) - CHUNK_GRACE).exclude(
        Exists(File.objects.filter(blob_id=OuterRef("id")))
    )
    count, size = orphans.count(), orphans.aggregate(s=Sum("size"))["s"]
    print(f"chunks: {count} unreferenced blobs older than 1 h, {gib(size)}")
    if count and not dry_run:
        asyncio.run(_delete_file_blobs(orphans, "unreferenced (ERR-15)"))


def retention(apply):
    from django.db.models import Exists, OuterRef
    from apps.difs.models import DebugInformationFile
    from apps.files.models import File
    from apps.sourcecode.models import DebugSymbolBundle

    difs = {dif.id: dif for dif in DebugInformationFile.objects.select_related("file", "project")}
    symbols = [
        Symbol(dif.id, dif.project.slug, dif.name, family(dif), dif.created, dif.file.size) for dif in difs.values()
    ]
    now = datetime.now(timezone.utc)
    from django.core.cache import cache

    dated = fetch_tags(cache.get(TAG_CACHE_KEY) or {})
    cache.set(TAG_CACHE_KEY, dated, timeout=None)
    tags = tags_by_platform(dated)
    floors, live = fetch_floors(tags)
    print("floors: " + ", ".join(f"{platform} {floors[platform]}" for platform in TAG_PLATFORMS))
    print(f"keeping per platform: the last {KEEP_RELEASES} releases + the advertised one + the floor release, nothing below the floor")
    drop = select_by_version(symbols, floors, tags, now, live=live)
    gone = {symbol.id for symbol, _ in drop}
    for symbol, version in sorted(drop, key=lambda entry: entry[0].created):
        label = ".".join(map(str, version))
        print(f"  {symbol.created:%Y-%m-%d %H:%M} {symbol.project} {symbol.name} {symbol.family[2:]} {label} {gib(symbol.size)}")
    total = defaultdict(lambda: [0, 0])
    for symbol in symbols:
        row = total[platform_of(symbol) or f"{symbol.project} (no version)"]
        row[symbol.id in gone] += symbol.size
    for name, (kept, dropped) in sorted(total.items()):
        print(f"{name}: keep {gib(kept)}, drop {gib(dropped)}")
    print(f"retention: {'deleting' if apply else 'would delete'} {len(drop)} of {len(symbols)} files")
    if not apply or not drop:
        return
    file_ids = {difs[id].file_id for id in gone}
    DebugInformationFile.objects.filter(id__in=gone).delete()
    File.objects.filter(id__in=file_ids).exclude(
        Exists(DebugInformationFile.objects.filter(file_id=OuterRef("id")))
    ).exclude(Exists(DebugSymbolBundle.objects.filter(file_id=OuterRef("id")))).exclude(
        Exists(DebugSymbolBundle.objects.filter(sourcemap_file_id=OuterRef("id")))
    ).delete()


def alert(reason):
    """Mails GlitchTip's superusers through GlitchTip's own mail settings."""
    try:
        from django.conf import settings
        from django.contrib.auth import get_user_model
        from django.core.mail import send_mail

        to = [user.email for user in get_user_model().objects.filter(is_superuser=True, is_active=True) if user.email]
        if to:
            body = f"{reason}\n\nThe debug files keep growing until it runs. .github/hetzner/README.md (#EXP-2147)."
            send_mail("GlitchTip debug-file retention did not run", body, settings.DEFAULT_FROM_EMAIL, to)
            print(f"alert mailed to {len(to)} superuser(s)")
        else:
            print("alert: no superuser with an email")
    except Exception as error:
        print(f"alert mail failed: {error}")


if __name__ == "__main__":
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command not in ("chunks", "retention"):
        sys.exit("usage: glitchtip_maintenance.py chunks [--dry-run] | retention [--apply]")
    setup()
    if command == "chunks":
        chunks("--dry-run" in sys.argv)
    else:
        apply = "--apply" in sys.argv and "--dry-run" not in sys.argv
        try:
            retention(apply)
        except Exception as error:
            # A refused or failed run must reach a person (#ERR-40: it failed
            # silently for days): GlitchTip mails its superusers, then exits 1
            # (Coolify marks the scheduled task failed).
            reason = f"retention {'refused' if isinstance(error, Refused) else 'failed'}, nothing deleted: {error}"
            alert(reason)
            sys.exit(reason)
        chunks(not apply)
