plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.ksp)
    alias(libs.plugins.hilt)
    alias(libs.plugins.google.services)
    alias(libs.plugins.license)
}

// EXP-375 third-party notices. `licenseProductionReleaseReport` resolves the
// shipped runtime graph — which is what the BOMs actually expand to, not the ~49
// aliases in libs.versions.toml — and writes
// app/build/reports/licenses/licenseProductionReleaseReport.json.
// packages/licenses/scripts/collect-android.ts parses that into
// packages/licenses/inventory/android.json.
//
// JSON only, and NOTHING is copied into assets/: the merge step owns
// app/src/main/assets/NOTICES.txt and a plugin writing there would fight the
// drift gate.
licenseReport {
    generateCsvReport = false
    generateHtmlReport = false
    generateJsonReport = true
    copyCsvReportToAssets = false
    copyHtmlReportToAssets = false
    copyJsonReportToAssets = false
}

// Release signing is fed by gradle properties or environment variables so CI can inject a
// keystore without committing it. When RELEASE_STORE_FILE is absent (e.g. pre-keystore CI or
// local dev) the release build stays UNSIGNED — assembleRelease keeps working, so the pipeline
// stays green until a keystore exists. Generate the upload keystore
// once with keytool (RSA 2048, alias `upload`) and keep it outside the repo.
fun releaseProp(name: String): String? =
    (project.findProperty(name) as String?) ?: System.getenv(name)

val releaseStoreFile = releaseProp("RELEASE_STORE_FILE")
val releaseStorePassword = releaseProp("RELEASE_STORE_PASSWORD")
val releaseKeyAlias = releaseProp("RELEASE_KEY_ALIAS")
val releaseKeyPassword = releaseProp("RELEASE_KEY_PASSWORD")

// VAPP-40 / EXP-1457: ONE eNet library, the FULL `exponential-net-ffi` node
// (iroh + chat + the push functions): the app's per-account nodes and the FCM
// service's `pushOpen` (EXP-1435) load the same library (#PERF-11: inside
// `libexponential_mobile_ffi.so`, below).
// The push-only build is not linked any more: same library and package names,
// so the two could never ship side by side anyway, and an FCM service runs in
// the app process (no NSE-style memory cap as on iOS). The Kotlin binding is a
// COMMITTED source; the `.so` per ABI is built by `buildMobileFfi` (cargo-ndk,
// below) into out/jniLibs (gitignored). A build without it still runs: every
// facade call is guarded (the FCM service registers its bare token, the
// nodes stay off).
val repoRoot: File = rootDir.parentFile.parentFile
val enetFfiCrate = File(repoRoot, "apps/desktop/crates/exponential-net-ffi")
/** The host library the JVM unit tests load through JNA (`cargo build -p exponential-net-ffi --release --features cli`). */
val cargoTarget = System.getenv("CARGO_TARGET_DIR")?.let(::File) ?: File(repoRoot, "apps/desktop/target")
val cargoNdk: File? = (System.getenv("PATH").orEmpty().split(File.pathSeparator).map { File(it, "cargo-ndk") } +
    File(System.getProperty("user.home"), ".cargo/bin/cargo-ndk")).firstOrNull { it.canExecute() }

val engineFfiCrate = File(repoRoot, "apps/desktop/crates/eengine-ffi")
/** #EDE-114: the chat store's facade (S3); its host build loads in the JVM tests (`cargo build -p chat-store-ffi --release`). */
val chatStoreFfiCrate = File(repoRoot, "apps/desktop/crates/chat-store-ffi")
/** #EXP-2444: the domain core's facade (P4a: the CI page group); its host build loads in the JVM smoke test (`cargo build -p domain-ffi --release`). */
val domainFfiCrate = File(repoRoot, "apps/desktop/crates/domain-ffi")
/** #EXP-2746: the phone runner's facade (the on-device model, the pickup); its host build loads in the JVM tests (`cargo build -p phone-runner-ffi --release`). */
val phoneRunnerFfiCrate = File(repoRoot, "apps/desktop/crates/phone-runner-ffi")

// #PERF-11: the app's ONE native library. eNet (above), the Engine (#VAPP-272:
// the apps' record outbox, `SyncedRecordStore`) and genUI's painter core ship
// linked into `libexponential_mobile_ffi.so` (crates/exponential-mobile-ffi):
// one Rust std and one copy of what the three share, instead of a .so each.
// Their Kotlin bindings stay COMMITTED sources (eNet's and the Engine's below,
// genUI's in `:ui-compose`); MobileNativeLibrary points them at this library.
// cargo-ndk before merge*JniLibFolders: arm64-v8a, armeabi-v7a, x86_64 with the
// `mobile` profile (LTO, stripped, 16 KB-aligned LOAD segments). Up to date while
// the facades' sources and Cargo.lock are unchanged. ENET_SKIP_NATIVE=1 (or no
// cargo-ndk on this machine) skips it and keeps whatever out/jniLibs holds.
val mobileFfiCrate = File(repoRoot, "apps/desktop/crates/exponential-mobile-ffi")
val buildMobileFfi = tasks.register<Exec>("buildMobileFfi") {
    description = "Builds the app's one Rust .so per ABI (apps/desktop/crates/exponential-mobile-ffi/build-android.sh)."
    val desktop = File(repoRoot, "apps/desktop")
    val crates = listOf("exponential-mobile-ffi", "exponential-net-ffi", "enet-core", "eengine-ffi", "eengine", "exponential-ui-ffi", "eui-core", "eui-motion", "chat-store-ffi", "chat-store", "domain-ffi", "domain", "phone-runner-ffi", "phone-runner", "runner-core")
    crates.forEach { inputs.dir(File(desktop, "crates/$it/src")) }
    inputs.files(crates.map { File(desktop, "crates/$it/Cargo.toml") } + File(mobileFfiCrate, "build-android.sh") + File(desktop, "Cargo.lock"))
    inputs.property("abis", System.getenv("ABIS") ?: "")
    outputs.dir(File(mobileFfiCrate, "out/jniLibs"))
    onlyIf("cargo-ndk is installed and ENET_SKIP_NATIVE is unset") {
        // CI never ships an app without its native library. An explicit
        // ENET_SKIP_NATIVE=1 skips first (gate's `android` job: the JVM tests
        // load the facades' host builds); CI without it still throws.
        if (System.getenv("ENET_SKIP_NATIVE") == "1") {
            false
        } else {
            if (cargoNdk == null && System.getenv("CI") == "true") throw GradleException("cargo-ndk not found: CI must build the native library")
            cargoNdk != null
        }
    }
    environment("PATH", listOfNotNull(cargoNdk?.parent, System.getenv("PATH")).joinToString(File.pathSeparator))
    commandLine("bash", File(mobileFfiCrate, "build-android.sh").absolutePath)
}
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach { dependsOn(buildMobileFfi) }

// VAPP-110: the app host's assets = the shared package's `extension.json`
// alone (its `templates/` are SDK samples, not built-in apps).
val appHostAssetsDir = layout.buildDirectory.dir("generated/appHostAssets")
val syncAppHostAssets = tasks.register<Sync>("syncAppHostAssets") {
    from("../../../packages/ui/exponential-ui") { include("extension.json") }
    into(appHostAssetsDir)
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(syncAppHostAssets) }

// EXP-1654: the styleguide specimens' sample pictures (`SpecimenSamples`), in
// DEBUG assets only (the styleguide captures' build): never in a release APK.
val specimenSamplesDir = layout.buildDirectory.dir("generated/specimenSamples")
val syncSpecimenSamples = tasks.register<Sync>("syncSpecimenSamples") {
    from("../../../packages/exponential-ui/samples") {
        include("samples.json", "*.png")
        into("samples")
    }
    into(specimenSamplesDir)
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(syncSpecimenSamples) }

// #EXP-2057: Robolectric's android-all jar (sdk 35, DeepLinkBackStackTest's
// `@Config`) comes through Gradle, so the seeded Gradle cache
// (seed-gradle-caches.yml) carries it, and Robolectric runs OFFLINE from
// `robolectric-jars`: never its own fetch from Maven Central (HTTP 429 on
// CI). As in eUI Compose (#EXP-2054). The coordinate follows the Robolectric
// version (4.17); after a bump a test names the jar it misses.
val robolectricRuntime: Configuration by configurations.creating {
    isTransitive = false
}
val robolectricJarsDir = layout.buildDirectory.dir("robolectric-jars")
val robolectricJars = tasks.register<Sync>("robolectricJars") {
    from(robolectricRuntime)
    into(robolectricJarsDir)
}

// #EXP-2499: the JVM unit tests load five Rust facades' host builds through
// JNA from `jna.library.path`. A missing one showed up as 14 reds of
// UnsatisfiedLinkError / NoClassDefFoundError, and so did one older than its
// crate's sources (a shared CARGO_TARGET_DIR). The test task checks them
// first and fails with the lib, the path searched and the command that
// rebuilds it. EXP_SKIP_HOST_LIB_CHECK=1 skips the check.
class HostLib(val lib: String, val build: String, val crates: List<String>)
val hostLibs = listOf(
    HostLib("exponential_net_ffi", "cargo build -p exponential-net-ffi --release --features cli", listOf("enet-core", "exponential-net-ffi")),
    HostLib("eengine_ffi", "cargo build -p eengine-ffi --release --features cli", listOf("eengine", "eengine-core", "eengine-express", "eengine-plan", "eengine-ffi", "eui-core")),
    HostLib("chat_store_ffi", "cargo build -p chat-store-ffi --release", listOf("chat-store", "chat-store-ffi")),
    HostLib("domain_ffi", "cargo build -p domain-ffi --release", listOf("domain", "domain-ffi", "eengine", "eengine-core", "eui-core", "uicore-model")),
    HostLib("exponential_ui_ffi", "cargo build -p exponential-ui-ffi --release", listOf("eui-core", "eui-motion", "exponential-ui-ffi")),
    HostLib("phone_runner_ffi", "cargo build -p phone-runner-ffi --release", listOf("phone-runner-ffi", "phone-runner", "runner-core")),
)
val hostLibDir = File(cargoTarget, "release")
fun hostLibFile(lib: String): File {
    val os = System.getProperty("os.name").lowercase()
    val name = when {
        os.contains("mac") -> "lib$lib.dylib"
        os.contains("win") -> "$lib.dll"
        else -> "lib$lib.so"
    }
    return File(hostLibDir, name)
}
/** The newest source (src/, build.rs, Cargo.toml) of the crates a host lib links, in ms. */
fun newestSource(crates: List<String>): Pair<File, Long>? =
    crates.map { File(repoRoot, "apps/desktop/crates/$it") }
        .flatMap { crate ->
            listOf(File(crate, "Cargo.toml"), File(crate, "build.rs")).filter { it.isFile } +
                File(crate, "src").walkTopDown().filter { it.isFile }.toList()
        }
        .maxByOrNull { it.lastModified() }
        ?.let { it to it.lastModified() }
fun hostLibProblems(): List<String> = hostLibs.mapNotNull { h ->
    val file = hostLibFile(h.lib)
    if (!file.isFile) return@mapNotNull "${file.name} is missing from $hostLibDir.\n    Build it: (cd apps/desktop && ${h.build})"
    val newest = newestSource(h.crates) ?: return@mapNotNull null
    if (newest.second > file.lastModified()) {
        "${file.name} in $hostLibDir is older than ${newest.first.relativeTo(repoRoot)}.\n    Rebuild it: (cd apps/desktop && ${h.build})"
    } else null
}

// #EXP-2430: Room exports every schema version here (committed); the
// AutoMigrations of the synced tables are generated from consecutive ones.
ksp {
    arg("room.schemaLocation", "$projectDir/schemas")
}

android {
    namespace = "com.exponential.app"
    compileSdk = 37

    testOptions {
        // JVM unit tests exercise classes that log via android.util.Log
        // (ShapeClient error paths); return defaults instead of throwing
        // "not mocked".
        unitTests.isReturnDefaultValues = true
        // #EXP-2382: Robolectric renders THE composer (material3's TextField
        // reads its own string resources).
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            it.dependsOn(robolectricJars)
            it.inputs.files(robolectricJars).withPropertyName("robolectricJars").withPathSensitivity(PathSensitivity.NAME_ONLY)
            // #EXP-2729: a failed test's log carries its whole cause chain, not
            // only `IllegalStateException at <test>.kt:<line>`: a one-off CI
            // failure is diagnosable from the job log alone.
            it.testLogging {
                events(org.gradle.api.tasks.testing.logging.TestLogEvent.FAILED)
                exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
                showCauses = true
                showStackTraces = true
            }
            it.systemProperty("robolectric.offline", "true")
            it.systemProperty("robolectric.dependency.dir", robolectricJarsDir.get().asFile.absolutePath)
            // #EXP-2231: genUI's binding picks android.system.SystemCleaner under
            // Robolectric, which runs on the JDK's internal CleanerFactory (as in
            // :ui-compose, #VAPP-291): the specimen renders draw its surfaces.
            it.jvmArgs("--add-exports=java.base/jdk.internal.ref=ALL-UNNAMED")
            // PushSealFixtureTest (EXP-1435) + the eNet install tests (EXP-1457): the
            // facade's host build + the shared vectors.
            it.systemProperty("jna.library.path", hostLibDir.absolutePath)
            // #EXP-2499: the host libs are inputs (a rebuilt lib never reuses a
            // cached pass) and are checked before any test runs.
            it.inputs.files(hostLibs.map { h -> hostLibFile(h.lib) })
                .withPropertyName("hostLibs").withPathSensitivity(PathSensitivity.NAME_ONLY)
            it.doFirst {
                val problems = if (System.getenv("EXP_SKIP_HOST_LIB_CHECK") == "1") emptyList() else hostLibProblems()
                if (problems.isNotEmpty()) {
                    throw GradleException(
                        "The JVM unit tests load Rust host libs through JNA (jna.library.path = $hostLibDir), " +
                            "and ${problems.size} of them can't be used:\n  - " + problems.joinToString("\n  - ") +
                            "\nSet CARGO_TARGET_DIR to the target you built into. EXP_SKIP_HOST_LIB_CHECK=1 skips this check.",
                    )
                }
            }
            it.systemProperty("exponential.push.sealFixture", File(repoRoot, "packages/domain-contract/fixtures/push-seal.json").absolutePath)
            it.systemProperty("exponential.enet.installFixture", File(repoRoot, "packages/domain-contract/fixtures/install-register.json").absolutePath)
            // EXP-1459: the sealed-content vectors (SealedContentFixtureTest).
            // #VAPP-45: the question-push vectors (QuestionPushFixtureTest).
            it.systemProperty("exponential.push.questionFixture", File(repoRoot, "packages/domain-contract/fixtures/question-push.json").absolutePath)
            it.systemProperty("exponential.enet.sealedFixture", File(repoRoot, "packages/domain-contract/fixtures/sealed-content.json").absolutePath)
            // VAPP-33: the steer-over-eNet envelope rules (SteerEnetTest).
            it.systemProperty("exponential.steer.enetFixture", File(repoRoot, "packages/domain-contract/fixtures/steer-enet.json").absolutePath)
            // #EXP-1504: eCore's shared rules (ECoreTest).
            it.systemProperty("exponential.ecore.fixture", File(repoRoot, "packages/ecore/fixtures/ecore.json").absolutePath)
            // #VAPP-324: the v7 time tracker (AppExpressTest).
            it.systemProperty("exponential.apps.timeTracker7", File(repoRoot, "samples/apps/v7/time-tracker/package.json").absolutePath)
            // #VAPP-340: the host boundary's `portEnvelope` (AppExpressPortsTest).
            it.systemProperty("exponential.apps.expressHost", File(repoRoot, "packages/eengine/fixtures/express-host.json").absolutePath)
            // #EXP-2444: the domain core's export list (DomainFfiSmokeTest).
            it.systemProperty("exponential.domain.exports", File(domainFfiCrate, "exports.json").absolutePath)
            // #EXP-2746: the phone runner's copy, defaults and hold cases (PhoneRunnerTest).
            it.systemProperty("exponential.phoneRunner.fixture", File(repoRoot, "packages/domain-contract/fixtures/phone-runner.json").absolutePath)
        }
    }

    sourceSets {
        getByName("main") {
            kotlin.srcDir(File(enetFfiCrate, "bindings/kotlin"))
            kotlin.srcDir(File(engineFfiCrate, "bindings/kotlin"))
            kotlin.srcDir(File(chatStoreFfiCrate, "bindings/kotlin"))
            kotlin.srcDir(File(domainFfiCrate, "bindings/kotlin"))
            kotlin.srcDir(File(phoneRunnerFfiCrate, "bindings/kotlin"))
            jniLibs.srcDir(File(mobileFfiCrate, "out/jniLibs"))
        }
    }

    defaultConfig {
        applicationId = "at.exponential"
        minSdk = 26
        targetSdk = 36
        versionCode = 277
        versionName = "0.14.194"

        // #LOGS-2: release CI mints one per build and uploads the R8 mapping
        // under it (build-android.yml); empty = no mapping to name.
        buildConfigField("String", "SENTRY_PROGUARD_UUID", "\"${releaseProp("SENTRY_PROGUARD_UUID").orEmpty()}\"")

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        vectorDrawables {
            useSupportLibrary = true
        }
    }

    signingConfigs {
        // Only materialize a release keystore when one is provided; otherwise release
        // builds fall through to an unsigned artifact (still installable via `adb`, and
        // signable/uploadable later — the Play Console can accept an upload key at first push).
        if (releaseStoreFile != null) {
            create("release") {
                storeFile = file(releaseStoreFile)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            // EXP-395: without R8 the three classes.dex files total ~33MB
            // uncompressed — that IS the install size users see. Shrinking
            // cuts dex to roughly a third; the R8 mapping rides the AAB
            // metadata so Play retraces crashes automatically.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (releaseStoreFile != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            // Package native symbol tables into the AAB so Play can symbolicate
            // crashes/ANRs in dependency .so libs (stripped before delivery).
            ndk {
                debugSymbolLevel = "SYMBOL_TABLE"
            }
        }
        debug {
            // Same applicationId as release so a single google-services.json
            // client (registered for at.exponential) covers both.
            isDebuggable = true
        }
        // EXP-1521/1522: what :macrobenchmark measures: the release build
        // (R8, no debuggable), profileable from the shell and signed with the
        // debug key so it installs next to nothing. Never shipped.
        create("benchmark") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
            isProfileable = true
            ndk { debugSymbolLevel = "NONE" }
        }
    }

    // VAPP-110: the app host's extension catalog (`extension.json`), byte for
    // byte what the web and desktop hosts install, synced from the shared
    // package (never copied into src/main/assets). Exponential ships no
    // built-in apps, so the package's `templates/` stay out of the APK.
    sourceSets["main"].assets.srcDir(appHostAssetsDir.get().asFile)
    sourceSets["debug"].assets.srcDir(specimenSamplesDir.get().asFile)

    // Product flavors mirror the iOS Tuist targets (Exponential / Exponential-Staging):
    // `production` ships the public cloud default, `staging` co-installs under a
    // `.staging` applicationId and defaults to next.exponential.at. The default
    // cloud URL + a staging flag are injected via BuildConfig (read by
    // AppConstants), and the launcher label via a per-flavor app_name resValue.
    flavorDimensions += "env"
    productFlavors {
        create("production") {
            dimension = "env"
            resValue("string", "app_name", "Exponential")
            // #EXP-1638: res/xml/shortcuts.xml's intents name the package (no
            // placeholders in resources), so it follows applicationIdSuffix.
            resValue("string", "shortcut_target_package", "at.exponential")
            buildConfigField("String", "DEFAULT_CLOUD_URL", "\"https://app.exponential.at\"")
            buildConfigField("boolean", "IS_STAGING", "false")
            // Host of the autoVerify https intent-filter (EXP-92 App Links);
            // must stay in lockstep with DEFAULT_CLOUD_URL.
            manifestPlaceholders["appLinkHost"] = "app.exponential.at"
        }
        create("staging") {
            dimension = "env"
            applicationIdSuffix = ".staging"
            versionNameSuffix = "-staging"
            resValue("string", "app_name", "Exp Staging")
            resValue("string", "shortcut_target_package", "at.exponential.staging")
            buildConfigField("String", "DEFAULT_CLOUD_URL", "\"https://next.exponential.at\"")
            buildConfigField("boolean", "IS_STAGING", "true")
            manifestPlaceholders["appLinkHost"] = "next.exponential.at"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
        // The flavors' resValue strings (AGP 9 turns the feature off by default).
        resValues = true
    }
    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
        // #PERF-11: the facades live in libexponential_mobile_ffi.so; a stray
        // standalone build (e.g. an old out/jniLibs) never ships next to it.
        jniLibs {
            excludes += listOf("**/libexponential_ui_ffi.so", "**/libexponential_net_ffi.so", "**/libeengine_ffi.so")
        }
    }
}

// Kotlin 2.4 removed the `android { kotlinOptions { } }` shim; the jvmTarget now
// lives in the KGP compilerOptions DSL and must stay in lockstep with the
// compileOptions source/target above (17).
kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

dependencies {
    implementation(project(":ui-compose-primitives"))
    // EXP-1280: the plan card renders an agent-authored eUI surface inline.
    implementation(project(":ui-compose"))
    implementation(libs.core.ktx)
    implementation(libs.core.splashscreen)
    implementation(libs.lifecycle.runtime.ktx)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.work.runtime.ktx)
    implementation(libs.lifecycle.process)
    implementation(libs.activity.compose)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.material3)
    implementation(libs.navigation.compose)

    implementation(libs.hilt.android)
    ksp(libs.hilt.compiler)
    implementation(libs.hilt.navigation.compose)

    implementation(libs.ktor.client.core)
    implementation(libs.ktor.client.okhttp)
    implementation(libs.okhttp)
    // #LOGS-2: crash/ANR/trace reporting through our backend (Observability.kt),
    // native crashes via the NDK module, network spans on the shared OkHttp engine.
    implementation(libs.sentry.android.core)
    implementation(libs.sentry.android.ndk)
    implementation(libs.sentry.android.navigation)
    implementation(libs.sentry.okhttp)
    implementation(libs.ktor.client.content.negotiation)
    implementation(libs.ktor.serialization.kotlinx.json)
    implementation(libs.ktor.client.logging)
    implementation(libs.ktor.client.websockets)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.core)
    implementation(libs.kotlinx.coroutines.android)

    implementation(libs.room.runtime)
    implementation(libs.room.ktx)
    // #EXP-1642: the system search index (AppSearch, platform storage on API 31+).
    implementation(libs.appsearch)
    implementation(libs.appsearch.platform.storage)
    implementation(libs.concurrent.futures.ktx)
    ksp(libs.room.compiler)

    implementation(libs.datastore.preferences)
    implementation(libs.security.crypto)
    implementation(libs.browser)
    // EXP-857: passkey login via CredentialManager (+ the Play Services
    // provider that serves the WebAuthn assertion below API 34).
    implementation(libs.credentials)
    implementation(libs.credentials.play.services.auth)
    implementation(libs.commonmark.core)
    implementation(libs.commonmark.ext.strikethrough)
    implementation(libs.commonmark.ext.tables)
    implementation(libs.coil.compose)
    implementation(libs.coil.network.ktor3)
    // EXP-824: inline video/audio playback + the upload-time 720p transcode.
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)
    implementation(libs.media3.transformer)
    implementation(libs.media3.effect)
    // EXP-1162: the Work screen's header + bottom-bar backdrop blur.
    implementation(libs.haze)
    implementation(libs.haze.blur)

    implementation(platform(libs.firebase.bom))
    implementation(libs.firebase.messaging)
    // EXP-1435 / VAPP-40: the eNet facade is reached over JNA (as :ui-compose's is).
    implementation("${libs.jna.aar.get()}@aar")

    // Play in-app updates — drives the immediate update flow from the EXP-104
    // "Update required" gate on production builds.
    implementation(libs.play.app.update.ktx)

    debugImplementation(libs.compose.ui.tooling)
    // ui-test-manifest contributes the activity used by createComposeRule; harmless
    // in normal debug builds, required for the screengrab instrumentation run.
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.ktor.client.mock)
    testImplementation(libs.jna.aar)
    // #ERR-27: the back-stack budget test drives the real NavController.
    testImplementation(libs.robolectric)
    robolectricRuntime("org.robolectric:android-all-instrumented:15-robolectric-13954326-i7")
    testImplementation(libs.navigation.testing)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.espresso.core)
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    // fastlane screengrab: Screengrab.screenshot() + LocaleTestRule for the
    // automated Play Store screenshot run (fastlane/Screengrabfile).
    androidTestImplementation(libs.screengrab)
}
