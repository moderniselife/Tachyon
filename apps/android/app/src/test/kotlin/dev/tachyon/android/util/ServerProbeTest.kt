package dev.tachyon.android.util

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class ServerProbeTest {
    @Test fun anAnswerIsUpExceptTheProxyOnes() {
        assertEquals(ServerState.Up, ServerProbe.classify(200))
        assertEquals(ServerState.Up, ServerProbe.classify(401))
        assertEquals(ServerState.Up, ServerProbe.classify(500))
        for (c in listOf(502, 503, 504)) assertEquals(ServerState.Down, ServerProbe.classify(c))
    }

    @Test fun refusedIsDownButTimeoutIsSlow() {
        assertEquals(ServerState.Down, ServerProbe.classifyFailure(java.net.ConnectException("refused")))
        assertEquals(ServerState.Down, ServerProbe.classifyFailure(java.net.UnknownHostException("x")))
        assertEquals(ServerState.Slow, ServerProbe.classifyFailure(java.io.InterruptedIOException("timeout")))
        assertEquals(ServerState.Slow, ServerProbe.classifyFailure(java.net.SocketTimeoutException("timeout")))
    }

    @Test fun downNeedsTwoLooks() = runBlocking {
        assertEquals(ServerState.Up, ServerProbe.confirmed(ServerState.Down) { ServerState.Up })
        assertEquals(ServerState.Down, ServerProbe.confirmed(ServerState.Down) { ServerState.Down })
        assertEquals(ServerState.Slow, ServerProbe.confirmed(ServerState.Slow) { error("no second look for slow") })
        assertEquals(ServerState.Up, ServerProbe.confirmed(ServerState.Up) { error("no second look for up") })
    }
}
