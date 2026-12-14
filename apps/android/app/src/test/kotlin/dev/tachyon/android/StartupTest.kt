package dev.tachyon.android

import android.os.Looper
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import dev.tachyon.android.data.LoginResponse
import dev.tachyon.android.data.TachyonJson
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.concurrent.TimeUnit

private fun fixture(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

/**
 * The app opens, signed in, on a phone and on a TV, and keeps running for a while as the server
 * answers: home, libraries, the profile's taste (with and without onboarding still to do).
 * An app that opens and crashes fails here, with the exception.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
abstract class StartupBase(private val onboard: Boolean) {
    companion object {
        /** Exceptions nothing caught, on any thread (on a device, each closes the app). */
        val crashes = java.util.concurrent.CopyOnWriteArrayList<Throwable>()

        @JvmStatic
        @org.junit.BeforeClass
        fun watchForCrashes() {
            Thread.setDefaultUncaughtExceptionHandler { _, e -> crashes += e }
        }
    }

    private val server = MockWebServer()
    val seen = java.util.Collections.synchronizedList(mutableListOf<String>())

    private fun answer(path: String): MockResponse {
        val p = path.substringBefore('?').removePrefix("/api/v1")
        val body = when {
            p == "/auth/me" || p == "/auth/profile" -> fixture("login.json")
            p == "/home" -> fixture("home.json")
            p == "/libraries" -> """[{"id":"l1","name":"Films","kind":"movies"},{"id":"l2","name":"Shows","kind":"shows"}]"""
            p == "/status" -> fixture("status.json")
            p == "/taste" -> """{"needsOnboarding":$onboard,"onboarded":${!onboard},"skipped":false,"genres":{"love":[],"avoid":[]},"titles":[]}"""
            p == "/taste/genres" -> """[{"id":"comedy","name":"Comedy","art":"/img/a/poster"},{"id":"drama","name":"Drama"}]"""
            p == "/taste/titles" -> """{"items":[]}"""
            p == "/discover" -> """{"genres":[],"rows":[],"personalised":false}"""
            p == "/preferences" -> fixture("preferences.json")
            p.startsWith("/img") -> return MockResponse().setResponseCode(404)
            else -> return MockResponse().setResponseCode(404).setBody("""{"error":"not found"}""")
        }
        return MockResponse().setHeader("content-type", "application/json").setBody(body)
    }

    @Before fun signIn() {
        // the app is made before this runs: anything it threw while starting is already in `crashes`
        ApplicationProvider.getApplicationContext<TachyonApp>()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                seen += "${request.method} ${request.path}"
                return answer(request.path.orEmpty())
            }
        }
        server.start()
        val app = ApplicationProvider.getApplicationContext<TachyonApp>()
        // a phone on Wi-Fi with internet (Robolectric's default network has no capabilities,
        // which the app reads as offline and opens on Downloads)
        val cm = app.getSystemService(android.net.ConnectivityManager::class.java)
        val caps = org.robolectric.shadows.ShadowNetworkCapabilities.newInstance()
        shadowOf(caps).addCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET)
        shadowOf(caps).addTransportType(android.net.NetworkCapabilities.TRANSPORT_WIFI)
        shadowOf(cm).setNetworkCapabilities(cm.activeNetwork, caps)
        val login = TachyonJson.decodeFromString(LoginResponse.serializer(), fixture("login.json"))
        runBlocking {
            app.container.store.setServer(server.url("/").toString().trimEnd('/'))
            app.container.store.setProfileSession(login, "p1")
        }
        // past "Who's watching?" (asked at every start): these open straight on Home
        app.container.pickedThisLaunch = true
    }

    @After fun stop() {
        server.shutdown()
    }

    @Test fun opensAndKeepsRunning() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            // Let the server's answers arrive and the screens settle (network on real threads,
            // the UI on the main looper).
            repeat(60) {
                shadowOf(Looper.getMainLooper()).idleFor(100, TimeUnit.MILLISECONDS)
                Thread.sleep(25)
            }
            scenario.onActivity { a -> assertTrue("the app closed; asked for $seen", !a.isFinishing) }
        }
        println("asked the server for: $seen")
        assertTrue("the app crashed: ${crashes.joinToString { it.stackTraceToString().take(1500) }}", crashes.isEmpty())
        assertTrue("it never asked the server for home; asked for $seen", seen.any { it.contains("/home") })
    }
}

class PhoneStartupTest : StartupBase(onboard = false)

class PhoneStartupWithOnboardingTest : StartupBase(onboard = true)

@Config(qualifiers = "television")
class TvStartupTest : StartupBase(onboard = false)

@Config(qualifiers = "television")
class TvStartupWithOnboardingTest : StartupBase(onboard = true)
