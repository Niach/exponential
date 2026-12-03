package com.exponential.app.ui.onboarding

import androidx.annotation.VisibleForTesting

/**
 * CAPTURE-ONLY seam for the screenshot suites (EXP-725).
 *
 * The wizard's later steps are only reachable by actually creating a team and
 * a board, which the styleguide lane must not do — it runs against the shared
 * seed and every mutation it makes leaks into every other lane's shots. So the
 * instrumentation test presets the step instead: set [startStep] before the
 * wizard mounts and it opens on that step as soon as its entry resolves.
 *
 * Nothing in the product reads or writes this — no route, no setting, no deep
 * link. It exists so `StyleguideScreenshotsTest` can photograph
 * `sg_onboarding-invite` and `sg_onboarding-devices`, and it stays inert in
 * every real run (a null default that only the test process ever changes).
 */
@VisibleForTesting
object OnboardingTestHooks {
    /** A team-setup.json step (`"invite"` = the people step, the lanes'
     *  older name) the wizard parks on once its entry resolved; null = none. */
    @Volatile
    var startStep: String? = null
}
