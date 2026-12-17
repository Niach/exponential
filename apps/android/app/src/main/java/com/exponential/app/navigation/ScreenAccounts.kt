package com.exponential.app.navigation

import android.os.Bundle
import androidx.compose.animation.AnimatedContentScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.hilt.navigation.HiltViewModelFactory
import androidx.lifecycle.DEFAULT_ARGS_KEY
import androidx.lifecycle.HasDefaultViewModelProviderFactory
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.viewmodel.CreationExtras
import androidx.lifecycle.viewmodel.MutableCreationExtras
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import androidx.navigation.NamedNavArgument
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import androidx.navigation.NavDeepLink
import androidx.navigation.NavGraphBuilder
import androidx.navigation.compose.composable
import androidx.navigation.compose.dialog
import androidx.compose.ui.window.DialogProperties
import com.exponential.app.data.auth.LocalScreenAccount
import com.exponential.app.data.auth.SCREEN_ACCOUNT_KEY

/**
 * #EXP-2782: no active account. A screen opened from a row of another
 * server shows THAT server: [open] names the account for the NEXT
 * navigation, a screen pushed over another inherits its account, and a tab
 * root (or anything else nothing names) reads the default. The account lives
 * in the nav entry's own saved state, so it survives process death, and is
 * handed to the entry's view models as a default argument
 * ([SCREEN_ACCOUNT_KEY], `screenAccountId`) and to its composables as
 * [LocalScreenAccount]. Nothing is switched and nothing else re-scopes.
 */
object ScreenAccounts {
    @Volatile
    private var pending: String? = null

    /** The account the next navigation's screen shows (null = inherit / default). */
    fun next(accountId: String?) {
        pending = accountId?.takeIf { it.isNotBlank() }
    }

    /** [next] + [navigate]: open a route on [accountId]'s server. */
    fun open(accountId: String?, navigate: () -> Unit) {
        next(accountId)
        try {
            navigate()
        } finally {
            pending = null
        }
    }

    /** The account a nav entry shows (null = the default). */
    fun of(entry: NavBackStackEntry): String? = entry.savedStateHandle.get<String>(SCREEN_ACCOUNT_KEY)

    /** Stamps every newly shown entry: the named account, else its opener's. */
    fun listener(): NavController.OnDestinationChangedListener {
        var lastId: String? = null
        var lastAccount: String? = null
        return NavController.OnDestinationChangedListener { controller, _, _ ->
            val entry = controller.currentBackStackEntry ?: return@OnDestinationChangedListener
            // A tab root shows every server (or the default): it never takes
            // an account, and a named one waits for the push over it
            // (`launchOnRoot` selects the tab first).
            if (entry.destination.route in MainTabs.routes) {
                lastId = entry.id
                lastAccount = null
                return@OnDestinationChangedListener
            }
            val handle = entry.savedStateHandle
            val named = pending
            pending = null
            when {
                named != null -> handle[SCREEN_ACCOUNT_KEY] = named
                handle.get<String>(SCREEN_ACCOUNT_KEY) != null -> Unit
                // A push over the screen it was opened from: that screen's account.
                entry.id != lastId && lastAccount != null && controller.previousBackStackEntry?.id == lastId ->
                    handle[SCREEN_ACCOUNT_KEY] = lastAccount
            }
            lastId = entry.id
            lastAccount = handle.get<String>(SCREEN_ACCOUNT_KEY)
        }
    }
}

/** [composable] whose screen reads its entry's account (see [ScreenAccounts]). */
fun NavGraphBuilder.accountComposable(
    route: String,
    arguments: List<NamedNavArgument> = emptyList(),
    deepLinks: List<NavDeepLink> = emptyList(),
    content: @Composable AnimatedContentScope.(NavBackStackEntry) -> Unit,
) = composable(route, arguments, deepLinks) { entry -> ScreenAccountScope(entry) { content(entry) } }

/** [dialog] whose content reads its entry's account (see [ScreenAccounts]). */
fun NavGraphBuilder.accountDialog(
    route: String,
    arguments: List<NamedNavArgument> = emptyList(),
    deepLinks: List<NavDeepLink> = emptyList(),
    dialogProperties: DialogProperties = DialogProperties(),
    content: @Composable (NavBackStackEntry) -> Unit,
) = dialog(route, arguments, deepLinks, dialogProperties) { entry -> ScreenAccountScope(entry) { content(entry) } }

/** Hands [entry]'s account to the view models and composables under it. */
@Composable
fun ScreenAccountScope(entry: NavBackStackEntry, content: @Composable () -> Unit) {
    val account = ScreenAccounts.of(entry)
    if (account == null) {
        content()
        return
    }
    val context = LocalContext.current
    val owner = remember(entry, account) { AccountEntryOwner(entry, account, HiltViewModelFactory(context, entry.defaultViewModelProviderFactory)) }
    CompositionLocalProvider(
        LocalViewModelStoreOwner provides owner,
        LocalScreenAccount provides account,
        content = content,
    )
}

/** The entry itself, its view models created with the account as a default argument. */
private class AccountEntryOwner(
    private val entry: NavBackStackEntry,
    private val account: String,
    override val defaultViewModelProviderFactory: ViewModelProvider.Factory,
) : ViewModelStoreOwner, HasDefaultViewModelProviderFactory {
    override val viewModelStore: ViewModelStore get() = entry.viewModelStore

    override val defaultViewModelCreationExtras: CreationExtras
        get() = MutableCreationExtras(entry.defaultViewModelCreationExtras).apply {
            val args = Bundle(get(DEFAULT_ARGS_KEY) ?: Bundle())
            args.putString(SCREEN_ACCOUNT_KEY, account)
            set(DEFAULT_ARGS_KEY, args)
        }
}

/** The per-account view model stores of one screen ([AccountScope]), cleared with it. */
class AccountStores : androidx.lifecycle.ViewModel() {
    private val stores = mutableMapOf<String, ViewModelStore>()

    fun of(accountId: String): ViewModelStore = synchronized(stores) { stores.getOrPut(accountId) { ViewModelStore() } }

    override fun onCleared() {
        synchronized(stores) {
            stores.values.forEach { it.clear() }
            stores.clear()
        }
    }
}

/**
 * #EXP-2782: a list that shows every signed-in server draws each server's
 * part under its own account: the view models made inside [content] read
 * [accountId] (their own store, kept by the screen's), its composables see it
 * as [LocalScreenAccount]. Inside, give `hiltViewModel` a key naming the
 * account (their saved state is keyed by it).
 */
@Composable
fun AccountScope(
    accountId: String,
    /** The view models' arguments instead of the screen's (null = the screen's);
     *  e.g. a composer moved to another server never re-applies its opener's seed. */
    args: Bundle? = null,
    content: @Composable () -> Unit,
) {
    val parent = checkNotNull(LocalViewModelStoreOwner.current) { "AccountScope needs a ViewModelStoreOwner" }
    val context = LocalContext.current
    val stores: AccountStores = androidx.lifecycle.viewmodel.compose.viewModel(parent)
    val owner = remember(parent, accountId, args) {
        val factory: ViewModelProvider.Factory = when (parent) {
            is NavBackStackEntry -> HiltViewModelFactory(context, parent.defaultViewModelProviderFactory)
            is HasDefaultViewModelProviderFactory -> parent.defaultViewModelProviderFactory
            else -> ViewModelProvider.NewInstanceFactory()
        }
        val base = (parent as? HasDefaultViewModelProviderFactory)?.defaultViewModelCreationExtras ?: CreationExtras.Empty
        AccountStoreOwner(stores.of(accountId), factory, base, accountId, args)
    }
    CompositionLocalProvider(
        LocalViewModelStoreOwner provides owner,
        LocalScreenAccount provides accountId,
        content = content,
    )
}

private class AccountStoreOwner(
    override val viewModelStore: ViewModelStore,
    override val defaultViewModelProviderFactory: ViewModelProvider.Factory,
    base: CreationExtras,
    account: String,
    replaceArgs: Bundle? = null,
) : ViewModelStoreOwner, HasDefaultViewModelProviderFactory {
    override val defaultViewModelCreationExtras: CreationExtras = MutableCreationExtras(base).apply {
        val args = Bundle(replaceArgs ?: get(DEFAULT_ARGS_KEY) ?: Bundle())
        args.putString(SCREEN_ACCOUNT_KEY, account)
        set(DEFAULT_ARGS_KEY, args)
    }
}
