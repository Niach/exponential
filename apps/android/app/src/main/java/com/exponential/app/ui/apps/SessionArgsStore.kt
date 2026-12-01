package com.exponential.app.ui.apps

import android.os.Bundle
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.hilt.navigation.HiltViewModelFactory
import androidx.lifecycle.DEFAULT_ARGS_KEY
import androidx.lifecycle.HasDefaultViewModelProviderFactory
import androidx.lifecycle.VIEW_MODEL_STORE_OWNER_KEY
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.viewmodel.CreationExtras
import androidx.lifecycle.viewmodel.MutableCreationExtras
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import androidx.navigation.NavBackStackEntry

/**
 * VAPP-110: an embedded conversation's OWN [ViewModelStoreOwner] whose
 * view models read `sessionId` = [sessionId] from their SavedStateHandle,
 * as if they sat on the `chat/{sessionId}` route (the chat screen's
 * [com.exponential.app.ui.chat.ChatViewModel] serves the app editor's
 * chat unchanged). Cleared when it leaves composition (the
 * [com.exponential.app.ui.components.PageViewModelStore] rule).
 */
@Composable
fun SessionArgsStore(sessionId: String, content: @Composable () -> Unit) =
    ArgsStore("sessionId", sessionId, content)

/**
 * The [SessionArgsStore] rule for any one route argument: view models inside
 * [content] read [key] = [value] from their SavedStateHandle (#FEED-239: an
 * agent's settings opened IN the chat read `agentId` as on
 * `settings/agent/{agentId}`). Cleared when it leaves composition.
 */
@Composable
fun ArgsStore(key: String, value: String, content: @Composable () -> Unit) = ArgsStore(mapOf(key to value), content = content)

/**
 * [ArgsStore] over several arguments; a null one is dropped.
 *
 * #EXP-2244: with [retained] the view models outlive [content] leaving
 * composition: they live in [retained] (whose owner clears it) until
 * [retainKey] or [values] change. The Assistant tab's chat keeps its loaded
 * transcript across tab switches this way.
 */
@Composable
fun ArgsStore(
    values: Map<String, String?>,
    retained: RetainedArgsStore? = null,
    retainKey: Any? = null,
    content: @Composable () -> Unit,
) {
    val parent = checkNotNull(LocalViewModelStoreOwner.current) { "ArgsStore needs a ViewModelStoreOwner" }
    val context = LocalContext.current
    val owner = remember(parent, values, retained, retainKey) {
        val factory: ViewModelProvider.Factory = when (parent) {
            is NavBackStackEntry -> HiltViewModelFactory(context, parent.defaultViewModelProviderFactory)
            is HasDefaultViewModelProviderFactory -> parent.defaultViewModelProviderFactory
            else -> ViewModelProvider.NewInstanceFactory()
        }
        val base = (parent as? HasDefaultViewModelProviderFactory)?.defaultViewModelCreationExtras ?: CreationExtras.Empty
        val extras = MutableCreationExtras(base).apply {
            val args = Bundle(base[DEFAULT_ARGS_KEY] ?: Bundle())
            values.forEach { (key, value) -> if (value == null) args.remove(key) else args.putString(key, value) }
            set(DEFAULT_ARGS_KEY, args)
        }
        val store = retained?.storeFor(retainKey to values) ?: ViewModelStore()
        ArgsOwner(factory, extras, store).also { owner ->
            // Release train 2026-10-23 (VAPP-110): `createSavedStateHandle`
            // caches each view model's handle in the VIEW_MODEL_STORE_OWNER's
            // store under the view model's key; left on the editor screen's
            // entry, new [values] would get the old handle (old values). Keyed to this owner, the handle dies with it.
            extras[VIEW_MODEL_STORE_OWNER_KEY] = owner
        }
    }
    DisposableEffect(owner) {
        // A retained store outlives the composition; its owner clears it.
        onDispose { if (retained == null) owner.viewModelStore.clear() }
    }
    CompositionLocalProvider(LocalViewModelStoreOwner provides owner, content = content)
}

private class ArgsOwner(
    override val defaultViewModelProviderFactory: ViewModelProvider.Factory,
    override val defaultViewModelCreationExtras: CreationExtras,
    override val viewModelStore: ViewModelStore,
) : ViewModelStoreOwner, HasDefaultViewModelProviderFactory

/**
 * #EXP-2244: the ONE view model store a retaining [ArgsStore] keeps while its
 * content is out of composition. Only the store is held (never the owner: its
 * factory names an Activity). Another key clears the previous store; whoever
 * owns this clears the last one ([clear]: the signed-in shell, when it leaves
 * or the account changes).
 */
class RetainedArgsStore {
    private var key: Any? = null
    private var store: ViewModelStore? = null

    fun storeFor(key: Any): ViewModelStore {
        val kept = store
        if (kept != null && this.key == key) return kept
        kept?.clear()
        this.key = key
        return ViewModelStore().also { store = it }
    }

    fun clear() {
        store?.clear()
        store = null
        key = null
    }
}
