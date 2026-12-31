// VAPP-89: `at.exponential:eui-compose`, the Compose painter of the Exponential
// UI SDK. One AAR = the UniFFI facade `exponential-ui-ffi` (its `.so` for
// arm64-v8a, armeabi-v7a and x86_64, built by
// apps/desktop/crates/exponential-ui-ffi/build-android.sh) + the generated
// Kotlin bindings (a committed source, package `at.exponential.ui.ffi`) + the
// painter. Depends on nothing from the Exponential app.
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
    id("maven-publish")
    // Test-only: the component image snapshots (src/test/snapshots/images).
    alias(libs.plugins.roborazzi)
}

val repoRoot = rootDir.parentFile.parentFile
val ffiCrate = File(repoRoot, "apps/desktop/crates/exponential-ui-ffi")
/** The host dylib the JVM unit tests load through JNA (the release build of the facade). */
val cargoTarget = System.getenv("CARGO_TARGET_DIR")?.let(::File) ?: File(repoRoot, "apps/desktop/target")
// #PERF-11: a host that links the facade into its own native library (the
// Exponential app: `libexponential_mobile_ffi.so`, apps/android/gradle.properties)
// sets `exponential.uiFfi.linkedByHost=true`: no `.so` of our own is built or packaged.
val ffiLinkedByHost = findProperty("exponential.uiFfi.linkedByHost") == "true"

// #EXP-2054: Robolectric's android-all jar (sdk 34, every test's `@Config`)
// comes through Gradle, so the seeded Gradle cache (seed-gradle-caches.yml)
// carries it, and Robolectric runs OFFLINE from `robolectric-jars`: never its
// own fetch from Maven Central (HTTP 429 on CI). The coordinate follows the
// Robolectric version (4.17); after a bump a test names the jar it misses.
// A plain string, not the catalog: apps/android includes this module with
// its own `libs`.
val robolectricRuntime: Configuration by configurations.creating {
    isTransitive = false
}
val robolectricJarsDir = layout.buildDirectory.dir("robolectric-jars")
val robolectricJars = tasks.register<Sync>("robolectricJars") {
    from(robolectricRuntime)
    into(robolectricJarsDir)
}

// The facade's `.so` per ABI, built here (cargo-ndk, before merge*JniLibFolders)
// so a plain gradle build (the app's included `:ui-compose`, the runner, a
// fresh worktree) never packages an app host without it: opening an app would
// crash on `libexponential_ui_ffi.so` not found. Up to date while the facade's
// sources and Cargo.lock are unchanged; ABIS narrows it (build-android.sh).
// ENET_SKIP_NATIVE=1 (or no cargo-ndk on this machine) skips it and keeps
// whatever out/jniLibs holds; CI fails without cargo-ndk.
val cargoNdk: File? = (System.getenv("PATH").orEmpty().split(File.pathSeparator).map { File(it, "cargo-ndk") } +
    File(System.getProperty("user.home"), ".cargo/bin/cargo-ndk")).firstOrNull { it.canExecute() }
val buildUiFfi = tasks.register<Exec>("buildUiFfi") {
    description = "Builds the Exponential UI facade .so per ABI (apps/desktop/crates/exponential-ui-ffi/build-android.sh)."
    val desktop = File(repoRoot, "apps/desktop")
    inputs.dir(File(ffiCrate, "src"))
    listOf("eui-core", "eui-motion").forEach { inputs.dir(File(desktop, "crates/$it/src")) }
    inputs.files(
        File(ffiCrate, "build-android.sh"), File(ffiCrate, "Cargo.toml"), File(desktop, "crates/eui-core/Cargo.toml"),
        File(desktop, "crates/eui-motion/Cargo.toml"), File(desktop, "Cargo.lock"),
    )
    inputs.property("abis", System.getenv("ABIS") ?: "")
    outputs.dir(File(ffiCrate, "out/jniLibs"))
    onlyIf("cargo-ndk is installed, ENET_SKIP_NATIVE is unset and the host does not link the facade itself") {
        if (ffiLinkedByHost || System.getenv("ENET_SKIP_NATIVE") == "1") return@onlyIf false
        if (cargoNdk == null && System.getenv("CI") == "true") throw GradleException("cargo-ndk not found: CI must build the Exponential UI .so")
        System.getenv("ENET_SKIP_NATIVE") != "1" && cargoNdk != null
    }
    environment("SKIP_BINDINGS", "1")
    environment("PATH", listOfNotNull(cargoNdk?.parent, System.getenv("PATH")).joinToString(File.pathSeparator))
    commandLine("bash", File(ffiCrate, "build-android.sh").absolutePath)
}
tasks.matching { it.name.startsWith("merge") && it.name.endsWith("JniLibFolders") }.configureEach { dependsOn(buildUiFfi) }

// #EXP-2691: the HOST build of the facade the JVM unit tests load through JNA
// (`$CARGO_TARGET_DIR/release`), rebuilt before every test task. No outputs
// are declared, so Gradle never skips it: cargo is the freshness authority (a
// no-op when the lib matches these sources, a rebuild when it doesn't, also
// when another worktree on the same shared target built it last). The lib is
// then a content-hashed input of the test tasks, so a changed lib reruns a
// cached test task. A stale lib once recorded a snapshot CI's fresh build did
// not match and bounced six merge trains (#EXP-2668).
// `--features cli` = run-binding-tests.sh's build, so the two share one lib.
val hostUiFfi = File(cargoTarget, "release/${System.mapLibraryName("exponential_ui_ffi")}")
// A Gradle daemon started outside a login shell may lack ~/.cargo/bin on PATH.
val cargo: String = (System.getenv("PATH").orEmpty().split(File.pathSeparator).map { File(it, "cargo") } +
    File(System.getProperty("user.home"), ".cargo/bin/cargo")).firstOrNull { it.canExecute() }?.absolutePath ?: "cargo"
val buildHostUiFfi = tasks.register<Exec>("buildHostUiFfi") {
    description = "Builds the Exponential UI facade for this host (cargo build -p exponential-ui-ffi --release --features cli), the lib the JVM unit tests load."
    workingDir = File(repoRoot, "apps/desktop")
    environment("CARGO_TARGET_DIR", cargoTarget.absolutePath)
    commandLine(cargo, "build", "--locked", "-p", "exponential-ui-ffi", "--release", "--features", "cli")
    doLast {
        if (!hostUiFfi.isFile) throw GradleException("cargo built no ${hostUiFfi.absolutePath}")
    }
}

// The Maven coordinates (the POM maps project dependencies through them).
// `-PuiVersion=…` sets the release version (VAPP-91).
group = "at.exponential"
version = (findProperty("uiVersion") as String?) ?: "0.3.0"

android {
    namespace = "at.exponential.ui"
    compileSdk = 37

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    sourceSets {
        getByName("main") {
            // The committed UniFFI binding (regenerated by build-android.sh).
            kotlin.srcDir(File(ffiCrate, "bindings/kotlin"))
            // The native facade per ABI (gitignored; build-android.sh writes it).
            if (!ffiLinkedByHost) jniLibs.srcDir(File(ffiCrate, "out/jniLibs"))
        }
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.isReturnDefaultValues = true
        unitTests.all {
            it.dependsOn(robolectricJars)
            it.inputs.files(robolectricJars).withPropertyName("robolectricJars").withPathSensitivity(PathSensitivity.NAME_ONLY)
            it.systemProperty("robolectric.offline", "true")
            it.systemProperty("robolectric.dependency.dir", robolectricJarsDir.get().asFile.absolutePath)
            // #VAPP-291: the binding picks android.system.SystemCleaner at sdk 34, and
            // Robolectric's runs on the JDK's internal CleanerFactory.
            it.jvmArgs("--add-exports=java.base/jdk.internal.ref=ALL-UNNAMED")
            // JNA finds the facade's host build (buildHostUiFfi, #EXP-2691), an input by content.
            it.dependsOn(buildHostUiFfi)
            it.inputs.file(hostUiFfi).withPropertyName("hostUiFfi").withPathSensitivity(PathSensitivity.NONE)
            it.systemProperty("jna.library.path", hostUiFfi.parentFile.absolutePath)
            it.systemProperty("exponential.ui.fixtures", File(repoRoot, "packages/exponential-ui/fixtures").absolutePath)
            it.systemProperty("exponential.ui.record", System.getenv("EXPONENTIAL_UI_RECORD") ?: "")
            // VAPP-138: every pass's delta-patched nodes and paint are checked against a full read (off under the bench).
            it.systemProperty("exponential.ui.verifyDelta", System.getenv("EXPONENTIAL_UI_VERIFY_DELTA") ?: if (System.getenv("EXPONENTIAL_UI_BENCH") == "1") "" else "1")
            // ConformanceTest: the default report path and the renderer version (VAPP-91).
            it.systemProperty("exponential.ui.conformanceReport", File(repoRoot, ".conformance/exponential-ui-compose.json").absolutePath)
            it.systemProperty("exponential.ui.version", project.version.toString())
            // BenchSuiteTest (VAPP-105): runs under EXPONENTIAL_UI_BENCH=1 over the bench package's scenarios.
            it.systemProperty("exponential.ui.bench", System.getenv("EXPONENTIAL_UI_BENCH") ?: "")
            it.systemProperty("exponential.ui.benchRepeat", System.getenv("EXPONENTIAL_UI_BENCH_REPEAT") ?: "")
            it.systemProperty("exponential.ui.benchScenarios", File(repoRoot, "packages/exponential-ui-bench/scenarios").absolutePath)
            it.maxHeapSize = "3g"
            // One JVM per test class: the facade keeps ONE callback vtable per
            // process, registered by whichever classloader loaded the binding
            // last, so plain-JVM and Robolectric-sandbox classes must never
            // share a JVM ("UniffiHandleMap.get: Invalid handle").
            it.forkEvery = 1
            // Compose rules come from `androidx.compose.ui.test.junit4.v2` (#EXP-3031): the
            // v1 rule resumes effects on whatever thread woke them, so a picture finishing
            // on the IO dispatcher could run a frame's layout there while the test thread
            // measured ("performMeasureAndLayout called during measure layout").
            it.maxParallelForks = 2
            // A CI failure prints its whole stack (the short format names only the
            // test method's frame, never the coroutine body's failing line).
            it.testLogging.exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        }
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
            withJavadocJar()
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

/**
 * The generated catalog object (`packages/exponential-ui/generated/
 * ExponentialUICatalog.generated.kt`, `at.exponential.ui.ExponentialUICatalog`)
 * compiled into the painter: ONE file of that folder (it also holds the
 * themes table and the Swift and Rust outputs), copied into a source dir.
 */
abstract class CatalogSource : DefaultTask() {
    @get:InputFile
    abstract val source: RegularFileProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val from = source.get().asFile
        val dir = output.get().asFile
        dir.deleteRecursively()
        dir.mkdirs()
        from.copyTo(File(dir, from.name))
    }
}

val catalogSource = tasks.register<CatalogSource>("exponentialUiCatalogSource") {
    source.set(File(repoRoot, "packages/exponential-ui/generated/ExponentialUICatalog.generated.kt"))
    output.set(layout.buildDirectory.dir("generated/source/exponentialUiCatalog"))
}

/**
 * VAPP-105: the benchmark scenarios (every JSON file of
 * `packages/exponential-ui-bench/scenarios`) as ASSETS of the instrumented
 * test APK (`bench/<id>.json`), so `BenchSuiteInstrumentedTest` reads the
 * same contract on a device. (No `slash-star` in this comment: Kotlin nests
 * block comments, and one swallowed the dependencies block once.)
 */
abstract class BenchScenarios : DefaultTask() {
    @get:InputDirectory
    abstract val source: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val dir = output.get().asFile
        dir.deleteRecursively()
        val dest = File(dir, "bench")
        dest.mkdirs()
        source.get().asFile.listFiles { f -> f.extension == "json" }?.forEach { it.copyTo(File(dest, it.name)) }
    }
}

val benchScenarios = tasks.register<BenchScenarios>("exponentialUiBenchScenarios") {
    source.set(File(repoRoot, "packages/exponential-ui-bench/scenarios"))
    output.set(layout.buildDirectory.dir("generated/benchScenarios"))
}

/**
 * The bundled Inter faces (`src/main/res/font/inter_*.ttf`, #EXP-2215) and
 * `Inter Symbols` faces (`inter_symbols_*.ttf`, a subset of Inter), SIL OFL
 * 1.1, ship their licence: `OFL-Inter.txt` as the
 * Java resource `META-INF/OFL-Inter.txt` of the AAR's classes.jar.
 */
abstract class LicenceResources : DefaultTask() {
    @get:InputFile
    abstract val source: RegularFileProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val from = source.get().asFile
        val dir = output.get().asFile
        dir.deleteRecursively()
        val metaInf = File(dir, "META-INF")
        metaInf.mkdirs()
        from.copyTo(File(metaInf, from.name))
    }
}

val licenceResources = tasks.register<LicenceResources>("interSymbolsLicence") {
    source.set(file("OFL-Inter.txt"))
    output.set(layout.buildDirectory.dir("generated/licenceResources"))
}

androidComponents {
    // AGP 9's built-in Kotlin compiles `sources.kotlin` (Kotlin files under
    // `sources.java` are no longer picked up).
    onVariants { variant ->
        variant.sources.kotlin?.addGeneratedSourceDirectory(catalogSource, CatalogSource::output)
        variant.sources.resources?.addGeneratedSourceDirectory(licenceResources, LicenceResources::output)
        variant.androidTest?.sources?.assets?.addGeneratedSourceDirectory(benchScenarios, BenchScenarios::output)
    }
}

dependencies {
    api(project(":ui-compose-primitives"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.text)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.kotlinx.coroutines.core)
    implementation(libs.kotlinx.coroutines.android)
    implementation("${libs.jna.aar.get()}@aar")
    // VAPP-103: Video / AudioPlayer play their policed src (ExoPlayer; PlayerView = the platform controls).
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)

    testImplementation(libs.junit)
    testImplementation(libs.jna.aar)
    testImplementation(libs.robolectric)
    robolectricRuntime("org.robolectric:android-all-instrumented:14-robolectric-10818077-i7")
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    testImplementation(libs.compose.ui.test.manifest)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(libs.roborazzi.junit.rule)
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:${libs.versions.kotlinx.coroutines.get()}")
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    debugImplementation(libs.compose.ui.test.manifest)
}

publishing {
    publications {
        register<MavenPublication>("release") {
            groupId = "at.exponential"
            artifactId = "eui-compose"
            version = project.version.toString()
            afterEvaluate { from(components["release"]) }
            // The rest of the POM (url, licence, developers, scm): the root build script.
            pom {
                name.set("Exponential UI Compose")
                description.set("The Jetpack Compose renderer of the Exponential UI SDK: paints A2UI surfaces at the frames the Rust core computes, with the host runtime (transports, policy, sources).")
                licenses {
                    license {
                        name.set("OFL-1.1")
                        url.set("https://openfontlicense.org")
                        comments.set("The bundled Inter faces (res/font/inter_*.ttf) and Inter Symbols faces (res/font/inter_symbols_*.ttf, a subset of Inter); META-INF/OFL-Inter.txt")
                    }
                }
            }
        }
    }
}
