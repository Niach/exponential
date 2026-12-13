package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.InlineRefs
import com.exponential.app.domain.RepoPage
import com.exponential.app.ui.markdown.InlineRefSpecimen
import com.exponential.app.ui.markdown.LocalInlineRefSpecimen
import com.exponential.app.ui.markdown.LocalIssueRefBare
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.session.TranscriptBodyStyle
import com.exponential.app.ui.theme.AppBackground

// #EXP-2742 `inline-refs` (capture only, iOS `InlineRefsSpecimens` line for
// line): agent prose through THE tokenizer, every chip kind (issue, PR by
// state, branch, commit, CI run and job, repo, session, mention) over
// inline-refs.json's world, and a link to nothing synced left plain.

const val InlineRefsSpecimenTestId = "inline-refs-specimen"

private object SpecimenWorld : InlineRefs.World() {
    private val repos = listOf(RepoPage.LinkRepo("tools", "acme/tools", RepoPage.PROVIDER_ECODE, "r-tools"))
    private val pulls = mapOf(
        106 to InlineRefs.PullRow("Inline refs", "open"),
        7 to InlineRefs.PullRow("Old work", "merged"),
        8 to InlineRefs.PullRow("Dropped", "closed"),
    )

    override fun issue(identifier: String) = if (identifier == "EXP-42") InlineRefs.IssueRow("EXP-42", "Fix the flicker") else null
    override fun member(email: String) = if (email == "ana@acme.dev") "Ana" else null
    override fun session(id: String) = if (id == "s1") "Fix the flicker" else null
    override fun repos() = repos
    override fun pull(repo: RepoPage.LinkRepo, number: Int) = pulls[number]
    override fun ciRun(id: String) = if (id == "r1") InlineRefs.CiRunRow("test", 42, "failed") else null
    override fun ciJob(id: String) = if (id == "j1") InlineRefs.CiJobRow("r1", "gate", "failed") else null
}

val INLINE_REFS_SPECIMEN_LINES = listOf(
    "Opened ~/repos/tools/pulls/106 for #EXP-42 on ~/repos/tools/tree/exp/inline-refs, at ~/repos/tools/commits/9c72e28c6f.",
    "CI: ~/ci/r1?job=j1 failed in ~/ci/r1; ~/repos/tools/pulls/7 landed, ~/repos/tools/pulls/8 was dropped.",
    "Everything lives in ~/repos/tools, picked up from ~/sessions/s1. cc @ana@acme.dev",
    "Not synced here, so a plain link: ~/repos/tools/pulls/404",
)

@Composable
fun InlineRefsSpecimenScreen() {
    AppBackground {
        CompositionLocalProvider(
            LocalInlineRefSpecimen provides InlineRefSpecimen("acme", SpecimenWorld),
            LocalMarkdownBodyStyle provides TranscriptBodyStyle,
            LocalIssueRefBare provides true,
        ) {
            Box(Modifier.fillMaxSize().statusBarsPadding().testTag(InlineRefsSpecimenTestId)) {
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 24.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    for (line in INLINE_REFS_SPECIMEN_LINES) MarkdownView(line, modifier = Modifier.fillMaxWidth())
                }
            }
        }
    }
}
