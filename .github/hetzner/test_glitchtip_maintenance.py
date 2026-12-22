"""#EXP-2147: the symbol selection. Run: python3 .github/hetzner/test_glitchtip_maintenance.py"""

import unittest
from datetime import datetime, timedelta, timezone

import glitchtip_maintenance as m

NOW = datetime(2026, 11, 25, 16, 0, tzinfo=timezone.utc)
DAY0 = datetime(2026, 11, 1, tzinfo=timezone.utc)


def tags(*versions):
    """One release a day from DAY0."""
    return [(version, DAY0 + timedelta(days=i)) for i, version in enumerate(versions)]


def symbol(id, day, project="desktop", name="exp-desktop", arch="arm64", hours=2):
    created = DAY0 + timedelta(days=day, hours=hours)
    return m.Symbol(id, project, name, (project, name, arch, "macho"), created, 100)


TAGS = {"desktop": tags("0.14.1", "0.14.2", "0.14.3", "0.14.4", "0.14.5", "0.14.10")}
ALL = [symbol(i, i) for i in range(6)]


def dropped(symbols, floor, tag_map=TAGS, now=NOW, keep=3, live=None):
    return [s.id for s, _ in m.select_by_version(symbols, {"desktop": floor}, tag_map, now, keep, {"desktop": live})]


class Selection(unittest.TestCase):
    # keep_releases 3: the last 3 releases are 0.14.4, 0.14.5, 0.14.10.
    def test_keeps_the_last_three_and_the_floor_release(self):
        self.assertEqual(dropped(ALL, "0.14.3"), [0, 1])
        # 0.14.3 sits between the floor release and the last three: it goes.
        self.assertEqual(dropped(ALL, "0.14.2"), [0, 2])

    def test_prod_keeps_the_last_two(self):
        # #EXP-2920: 0.14.5 and 0.14.10 + the floor release.
        self.assertEqual(m.KEEP_RELEASES, 2)
        self.assertEqual(dropped(ALL, "0.14.2", keep=2), [0, 2, 3])

    def test_the_advertised_version_stays(self):
        # iOS in Apple's review: two newer tags exist, people still run 0.14.4.
        self.assertEqual(dropped(ALL, "0.14.2", keep=2, live="0.14.4"), [0, 2])
        # Never below the floor, and an unknown one adds nothing.
        self.assertEqual(dropped(ALL, "0.14.5", keep=2, live="0.14.4"), [0, 1, 2, 3])
        self.assertEqual(dropped(ALL, "0.14.2", keep=2, live="9.9.9"), [0, 2, 3])

    def test_a_floor_between_tags_keeps_the_oldest_release_above_it(self):
        self.assertEqual(dropped(ALL, "0.14.6"), [0, 1, 2, 3, 4])
        self.assertEqual(dropped(ALL, "0.14.1"), [1, 2])

    def test_nothing_below_the_floor_stays(self):
        # ERR-40: a raised floor prunes even the last releases below it.
        self.assertEqual(dropped(ALL, "0.14.10"), [0, 1, 2, 3, 4])
        self.assertEqual(dropped(ALL, "0.14.5"), [0, 1, 2, 3])

    def test_a_floor_above_every_known_release_keeps_the_newest(self):
        # The tag cache lags a new release: its uploads count as the newest known one.
        self.assertEqual(dropped(ALL, "0.15.0"), [0, 1, 2, 3, 4])

    def test_a_static_floor_no_longer_keeps_every_release_above_it(self):
        # ERR-40: one release a day under a floor that stays put.
        many = {"desktop": tags(*[f"0.14.{n}" for n in range(1, 11)])}
        files = [symbol(i, i) for i in range(10)]
        self.assertEqual(dropped(files, "0.14.2", many), [0, 2, 3, 4, 5, 6])

    def test_versions_compare_as_numbers(self):
        self.assertEqual(dropped(ALL, "0.14.9"), [0, 1, 2, 3, 4])
        self.assertGreater(m.parse_version("0.14.10"), m.parse_version("0.14.9"))

    def test_reports_the_version(self):
        self.assertEqual([v for _, v in m.select_by_version(ALL, {"desktop": "0.14.3"}, TAGS, NOW, 3)], [(0, 14, 1), (0, 14, 2)])

    def test_a_file_older_than_every_known_tag_is_kept(self):
        self.assertEqual(dropped([symbol(99, -3)] + ALL, "0.14.3"), [0, 1])

    def test_an_upload_soon_after_the_next_tag_counts_as_the_kept_release(self):
        # 0.14.3's build uploads 1 h after 0.14.4's tag... with 0.14.3 the floor release.
        late = symbol(98, 3, hours=1)
        self.assertNotIn(98, dropped([late] + ALL, "0.14.3"))

    def test_an_upload_long_after_a_tag_is_that_tags(self):
        late = symbol(98, 2, hours=5)  # 0.14.3's, which goes under floor 0.14.2
        self.assertIn(98, dropped([late] + ALL, "0.14.2"))

    def test_a_hotfix_tag_on_an_older_commit_never_makes_a_file_older(self):
        tag_map = {"desktop": TAGS["desktop"] + [("0.14.0", DAY0 + timedelta(days=5, hours=1))]}
        self.assertEqual(dropped(ALL, "0.14.5", tag_map), [0, 1, 2, 3])

    def test_an_unchanged_library_uploaded_once_long_ago_is_kept(self):
        # sentry-cli skips a build-id the server has: the one upload serves every later version.
        library = symbol(97, 0, project="android", name="libfoo.so")
        apps = [symbol(100 + i, i, project="android", name="libapp.so") for i in range(6)]
        got = m.select_by_version([library] + apps, {"android": "0.14.10"}, {"android": TAGS["desktop"]}, NOW, 3)
        self.assertEqual([s.id for s, _ in got], [100, 101, 102, 103, 104])

    def test_unknown_files_and_projects_are_kept(self):
        strange = [symbol(90, 0, name="libmystery.so"), symbol(91, 0, project="web")]
        self.assertEqual(dropped(strange + ALL, "0.14.3"), [0, 1])

    def test_a_fresh_upload_is_kept(self):
        now = DAY0 + timedelta(days=3, hours=4)
        self.assertEqual(dropped(ALL[:4], "0.14.10", now=now), [0, 1, 2])
        self.assertEqual(dropped([symbol(i, 0, hours=20 + i) for i in range(4)] + ALL[4:], "0.15.0", now=DAY0 + timedelta(hours=24)), [])


class Refusal(unittest.TestCase):
    def test_no_floor(self):
        for floor in (None, "", "latest", "0.14", "v0.14.3"):
            with self.assertRaises(m.Refused):
                dropped(ALL, floor)

    def test_one_platform_without_a_floor_refuses_the_whole_run(self):
        with self.assertRaises(m.Refused):
            m.select_by_version(ALL + [symbol(50, 1, project="ios", name="Exponential")], {"desktop": "0.14.3"}, TAGS, NOW)

    def test_no_or_too_few_releases(self):
        for tag_map in ({}, {"desktop": tags("0.14.1", "0.14.2")}, {"desktop": tags("nightly", "x")}):
            with self.assertRaises(m.Refused):
                dropped(ALL, "0.14.3", tag_map)

    def test_a_platform_never_loses_its_last_file(self):
        # Every file below the floor: the newest of the family still serves the floor release.
        self.assertEqual(dropped(ALL[:4], "0.14.5"), [0, 1, 2])


class Platforms(unittest.TestCase):
    def test_names(self):
        for project, name, platform in [
            ("desktop", "exp-desktop", "desktop"),
            ("desktop", "exp_desktop.pdb", "desktop"),
            ("desktop", "exp_desktop-0123456789abcdef", "desktop"),
            ("desktop", "D:\\a\\target\\release\\exp_desktop.pdb", "desktop"),
            ("desktop", "exponential", "cli"),
            ("desktop", "exponential-0123456789abcdef", "cli"),
            ("desktop", "exponential-shot", None),
            ("ios", "NotificationService", "ios"),
            ("android", "proguard", "android"),
            ("ede", "exponential-desktop", "ede"),
        ]:
            self.assertEqual(m.platform_of(symbol(1, 1, project=project, name=name)), platform, name)


class Ede(unittest.TestCase):
    COMPONENTS = {"0.2.1": "0.14.1", "0.2.2": "0.14.2", "0.2.3": "0.14.3", "0.2.4": "0.14.4", "0.2.5": "0.14.5", "0.2.6": "0.14.10"}
    VERSIONS = list(COMPONENTS)

    def floor(self, desktop_floor):
        asked = []
        found = m.ede_floor(desktop_floor, self.VERSIONS, lambda v: asked.append(v) or self.COMPONENTS[v])
        return found, asked

    def test_the_oldest_ede_whose_desktop_meets_the_floor(self):
        self.assertEqual(self.floor("0.14.3"), ("0.2.3", ["0.2.6", "0.2.5", "0.2.4", "0.2.3", "0.2.2"]))
        self.assertEqual(self.floor("0.14.6")[0], "0.2.6")

    def test_no_ede_meets_the_floor(self):
        self.assertEqual(self.floor("0.15.0")[0], "0.2.6")

    def test_no_desktop_floor(self):
        self.assertEqual(self.floor(None), (None, []))

    def test_ede_files_follow_the_same_rule(self):
        files = [symbol(i, i, project="ede", name="exponential-app.debug") for i in range(6)]
        floor, _ = self.floor("0.14.2")
        got = m.select_by_version(files, {"ede": floor}, {"ede": tags(*self.VERSIONS)}, NOW, 3)
        self.assertEqual([s.id for s, _ in got], [0, 2])


class Tags(unittest.TestCase):
    """fetch_tags against a fake GitHub (#EXP-2147: a 403 refused every run)."""

    def github(self, releases, ios=(), fail=False):
        calls = []

        def get_json(url):
            calls.append(url)
            if fail:
                raise m.urllib.error.HTTPError(url, 403, "rate limit exceeded", None, None)
            if "/releases?" in url:
                page = int(url.rsplit("=", 1)[1])
                return releases[(page - 1) * 100 : page * 100]
            if "matching-refs" in url:
                return [{"ref": f"refs/tags/{tag}"} for tag in ios]
            return {"commit": {"committer": {"date": "2026-11-20T10:00:00Z"}}}

        original = m.get_json
        m.get_json = get_json
        self.addCleanup(setattr, m, "get_json", original)
        return calls

    def release(self, tag, draft=False):
        return {"tag_name": tag, "draft": draft, "created_at": "2026-11-21T10:00:00Z"}

    def test_a_first_run_reads_every_page_and_dates_the_ios_tags(self):
        calls = self.github([self.release(f"desktop-v0.14.{n}") for n in range(150)] + [self.release("eui-v1.0.0"), self.release("cli-v0.14.9", draft=True)], ios=["ios-v0.14.1", "ios-vX"])
        found = m.fetch_tags({})
        self.assertEqual(len(found), 151)
        self.assertEqual(found["ios-v0.14.1"], "2026-11-20T10:00:00Z")
        self.assertEqual(sum("/releases?" in url for url in calls), 2)

    def test_a_cached_run_stops_at_the_first_page_without_news(self):
        releases = [self.release(f"desktop-v0.14.{n}") for n in range(250)]
        known = {r["tag_name"]: r["created_at"] for r in releases} | {"ios-v0.14.1": "2026-11-20T10:00:00Z"}
        calls = self.github(releases, ios=["ios-v0.14.1"])
        self.assertEqual(m.fetch_tags(known), known)
        self.assertEqual(len(calls), 2)  # one releases page + the iOS refs, no commit call

    def test_github_failing_falls_back_to_the_cache(self):
        self.github([], fail=True)
        self.assertEqual(m.fetch_tags({"desktop-v0.14.1": "2026-11-20T10:00:00Z"}), {"desktop-v0.14.1": "2026-11-20T10:00:00Z"})
        with self.assertRaises(m.Refused):
            m.fetch_tags({})

    def test_by_platform_keeps_desktop_and_cli_apart(self):
        tags = m.tags_by_platform({"desktop-v0.14.2": "2026-11-20T10:00:00Z", "cli-v0.14.2": "2026-11-20T10:00:00Z", "eui-v1.0.0": "2026-11-20T10:00:00Z"})
        self.assertEqual(sorted(tags), ["cli", "desktop"])


if __name__ == "__main__":
    unittest.main()
