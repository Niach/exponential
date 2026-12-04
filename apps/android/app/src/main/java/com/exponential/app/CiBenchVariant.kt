package com.exponential.app

import com.exponential.app.domain.CiPage
import com.exponential.app.domain.CiPageView

// #EXP-2452 perf rig (NOT committed): the PR's recompute, through the index
// (CiPageScreen now) and one-shot (the PR before the index).
object CiBenchVariant {
    fun variants(): List<Pair<String, () -> (CiPage.Input, CiPageView.State) -> Any>> = listOf(
        "ffi-index" to {
            val index = CiPage.Index()
            val f: (CiPage.Input, CiPageView.State) -> Any = { input, state ->
                val snap = CiPageView.snapshot(input, state, index)
                CiPageView.ciPageTree(input, state, snap) to snap.tabCounts
            }
            f
        },
        "ffi-oneshot" to {
            val f: (CiPage.Input, CiPageView.State) -> Any = { input, state ->
                val snap = CiPageView.snapshot(input, state)
                CiPageView.ciPageTree(input, state, snap) to snap.tabCounts
            }
            f
        },
    )
}
