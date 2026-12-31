package dev.tachyon.android.util

/** What a quick look at the server found. */
enum class ServerState { Up, Slow, Down }

/**
 * Telling a restart from a busy server. A restart refuses the connection, or a proxy in front
 * answers 502/503/504: that is [ServerState.Down] ("Tachyon is restarting"). Nothing coming back in
 * time is [ServerState.Slow]: the server is busy (a slow source, many streams starting), not away,
 * and the player keeps trying by itself. The same rules are in every app.
 */
object ServerProbe {
    /** Both words, so every screen says the same thing. */
    const val SLOW_TITLE = "Tachyon is slow to answer"

    fun slowText(live: Boolean, what: String, at: String) =
        if (live) "The server is busy right now, so $what is taking longer than usual. It isn't restarting. We keep trying and carry on by ourselves."
        else "The server is busy right now, so $what is taking longer than usual. It isn't restarting. We keep trying and carry on by ourselves from $at."

    /** An answer: anything but a proxy's 502/503/504 means Tachyon itself is there. */
    fun classify(status: Int): ServerState = if (status == 502 || status == 503 || status == 504) ServerState.Down else ServerState.Up

    /** No answer: a timeout is slow, a refused or unreachable connection is down. */
    fun classifyFailure(e: Throwable): ServerState {
        if (e is java.net.ConnectException || e is java.net.UnknownHostException || e is java.net.NoRouteToHostException) return ServerState.Down
        if (e is java.io.InterruptedIOException) return ServerState.Slow // OkHttp's call timeout and read timeouts
        return ServerState.Down
    }

    /** `Down` needs two looks in a row to agree: [second] is only asked after a first `Down`. */
    suspend fun confirmed(first: ServerState, second: suspend () -> ServerState): ServerState = if (first == ServerState.Down) second() else first
}
