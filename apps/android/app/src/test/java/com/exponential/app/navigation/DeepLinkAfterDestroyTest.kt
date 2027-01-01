package com.exponential.app.navigation

import android.app.Application
import android.content.Context
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.collectAsState
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import com.exponential.app.data.auth.AccountStore
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SecureStore
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.electric.SessionRows
import com.exponential.app.data.push.DeepLinkBus
import com.exponential.app.data.push.WebLinkResolver
import com.exponential.app.domain.InboxRoute
import com.exponential.app.ui.components.ComposeRig
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/**
 * #ERR-63: a link to a session waits on the server for the session's row while
 * Android destroys the activity. The wait is cancelled with the activity; the
 * resolver answered that cancel with "not synced", so the drain went on and
 * opened `session/{id}` on the destroyed activity's controller:
 * "State must be at least 'CREATED' to be moved to 'DESTROYED' in component …
 * route=session/{sessionId}". The link stays in the bus for the next activity.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class DeepLinkAfterDestroyTest {
    private val id = "0b0f5c1e-6d0a-4a53-9a5e-3a3c1d2e4f50"
    private val bus = DeepLinkBus()
    private val reads = AtomicInteger()
    private val answer = CompletableDeferred<Unit>()
    private val thrown = mutableListOf<Throwable>()
    private val activities = mutableListOf<ActivityController<ComponentActivity>>()
    private lateinit var holder: DatabaseHolder
    private lateinit var auth: AuthRepository
    private lateinit var resolver: WebLinkResolver
    private var nav: NavHostController? = null

    @Before
    fun setUp() {
        AssistantTab.ref = null
        val context = RuntimeEnvironment.getApplication()
        val accounts = AccountStore(SecureStore { context.getSharedPreferences("err63", Context.MODE_PRIVATE) })
        accounts.upsertAndActivate("https://example.test")
        accounts.resolveActiveAccount("t", null, null, "u1", false, null, false)
        holder = DatabaseHolder(context)
        auth = AuthRepository(accounts, holder)
        // The server answers a row read only once [answer] is given: no rows.
        val client = HttpClient(MockEngine { reads.incrementAndGet(); answer.await(); respond("[]") })
        resolver = WebLinkResolver(auth, holder, SessionRows(client, Json { ignoreUnknownKeys = true }, auth, holder))
    }

    @After
    fun tearDown() {
        answer.complete(Unit)
        activities.forEach { if (!it.get().isDestroyed) it.pause().stop().destroy() }
        auth.defaultAccountId.value?.let(holder::deleteFiles)
    }

    /** AppNavHost's drain with its session branch (`openSession`), over the real resolver. */
    @Composable
    private fun Shell() {
        val navController = rememberNavController().also { nav = it }
        val target by bus.target.collectAsState()
        LaunchedEffect(target, navController) {
            try {
                navController.drainDeepLink(target, ready = true, consume = bus::consume) { it ->
                    val link = it as DeepLinkBus.Target.Session
                    val session = resolver.sessionTarget(link.id, link.account)
                    val root = resolver.planChat(link.id, link.account)
                    val landing = resolver.planPageTarget(link.id, link.account)
                        ?.let { plan -> InboxRoute.landing(session, root, plan, plan = true) }
                        ?: InboxRoute.landing(session, root, resolver.waitingCard(link.id, link.account), plan = false)
                    navController.launchOnRoot(landingRoute(landing) ?: sessionTargetRoute(link.id, session), marker = null)
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                thrown += error
            }
        }
        NavHost(navController, startDestination = MainTabs.CHATS) {
            composable(MainTabs.CHATS) { Box {} }
            composable(Routes.SESSION_PATTERN) { Box {} }
        }
    }

    private fun open(): ComposeRig {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java).also { activities += it }
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        controller.setup()
        controller.get().setContent { Shell() }
        return ComposeRig(controller.get()).also { it.pump() }
    }

    /** Pumps the main looper (the reads run on real IO threads) until [done]. */
    private fun ComposeRig.until(what: String, done: () -> Boolean) {
        repeat(200) {
            if (done()) return
            pump()
            Thread.sleep(10)
        }
        assertTrue(what, done())
    }

    private fun top() = nav?.currentBackStackEntry?.destination?.route

    @Test
    fun `a link whose activity is destroyed while it resolves opens in the next activity`() {
        bus.openSession(id, rooted = true)
        val first = open()
        first.until("the session's row is asked for") { reads.get() > 0 }
        assertEquals(MainTabs.CHATS, top())

        activities.single().pause().stop().destroy()
        // Its view is off the window: only the main looper still runs.
        repeat(30) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            Thread.sleep(10)
        }
        assertEquals("nothing opens on the destroyed activity", emptyList<Throwable>(), thrown)
        assertEquals("the link waits for the next activity", DeepLinkBus.Target.Session(id, rooted = true), bus.target.value)

        answer.complete(Unit)
        val second = open()
        second.until("the link opens there") { top() == Routes.SESSION_PATTERN }
        assertEquals(id, nav?.currentBackStackEntry?.arguments?.getString("sessionId"))
        second.until("and once") { bus.target.value == null }
        assertNull(thrown.firstOrNull())
    }
}
