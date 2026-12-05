# `exponential-mobile-ffi`: the phone apps' one Rust library

#PERF-11. The Exponential Android and iOS apps link three UniFFI facades:
genUI's core ([`exponential-ui-ffi`](../exponential-ui-ffi)), the Engine
([`eengine-ffi`](../eengine-ffi)) and the P2P node
([`exponential-net-ffi`](../exponential-net-ffi)). Shipped as three libraries,
each carried its own Rust std and its own copy of everything they share
(serde, tokio, uniffi, ...). This crate links the three into ONE library;
the facades stay separate SDK crates, with their own bindings and releases.

#EDE-114 adds a fourth, the phones' chat store
([`chat-store-ffi`](../chat-store-ffi), namespace `chat_store_ffi`): SQLite
compiled in on Android, the system SQLite on iOS (GRDB's, in the same image).

#EXP-2444 adds a fifth, the shared domain core
([`domain-ffi`](../domain-ffi), namespace `domain_ffi`): `crates/domain` as
pure functions over value records (the CI page group first). On a phone
target `domain` embeds only the runtime keys of its fixtures (its build.rs),
not the test vectors.

| | Android | iOS |
|---|---|---|
| build | `build-android.sh` (the app's `buildMobileFfi` gradle task) | `build-ios.sh` |
| output | `out/jniLibs/<abi>/libexponential_mobile_ffi.so` | `out/ExponentialMobileFFI.xcframework` (device, simulator and, #EXP-2453, macOS slices), linked into ExpCore: the app (Tuist) and the plain SwiftPM package (`swift test --package-path apps/ios/ExpCore`, the macOS slice) both need it, so build it once and after every Rust change |
| bindings | the facades' committed Kotlin, pointed here by `MobileNativeLibrary` (`uniffi.component.<namespace>.libraryOverride`) | the facades' committed Swift; the symbols resolve against ExpCore |

Each facade keeps its UniFFI namespace, so their scaffolding symbols never
collide. On iOS `build-ios.sh` also writes header-only link stubs (marked
`LINK_STUB`) where the `ExponentialUI` and `ExponentialEngine` Swift packages
look for their xcframework, so the app does not link their code twice. The
facades' own `build-ios.sh` put the standalone libraries back (SDK tests, the
iOS runner).

Features are the ones both apps shipped before: genUI with its built-in
themes, the Engine without its bundled sqlite, the full P2P node with its
persistent blob store. The desktop app and the runners link the facades
directly, as before.
