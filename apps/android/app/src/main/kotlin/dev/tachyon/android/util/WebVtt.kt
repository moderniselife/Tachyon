package dev.tachyon.android.util

/** Just enough WebVTT to show cues ourselves, moved in time without reloading the stream. */
object WebVtt {
    data class Cue(val startMs: Long, val endMs: Long, val text: String)

    private val timing = Regex("""^\s*((?:\d+:)?\d{1,2}:\d{2}[.,]\d{3})\s*-->\s*((?:\d+:)?\d{1,2}:\d{2}[.,]\d{3})""")
    private val tag = Regex("<[^>]*>")

    fun time(s: String): Long {
        val parts = s.replace(',', '.').split(':')
        val (h, m, sec) = if (parts.size == 3) Triple(parts[0].toLong(), parts[1].toLong(), parts[2]) else Triple(0L, parts[0].toLong(), parts[1])
        val (whole, frac) = sec.split('.').let { it[0].toLong() to it.getOrElse(1) { "0" }.padEnd(3, '0').take(3).toLong() }
        return ((h * 60 + m) * 60 + whole) * 1000 + frac
    }

    fun parse(text: String): List<Cue> {
        val out = mutableListOf<Cue>()
        val lines = text.replace("\r\n", "\n").replace('\r', '\n').split('\n')
        var i = 0
        while (i < lines.size) {
            val m = timing.find(lines[i])
            if (m == null) { i++; continue }
            val start = time(m.groupValues[1])
            val end = time(m.groupValues[2])
            i++
            val body = StringBuilder()
            while (i < lines.size && lines[i].isNotBlank()) {
                if (body.isNotEmpty()) body.append('\n')
                body.append(lines[i].replace(tag, "").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " "))
                i++
            }
            if (body.isNotBlank() && end > start) out += Cue(start, end, body.toString())
        }
        return out.sortedBy { it.startMs }
    }

    /** The cues showing at [ms] (two can overlap). */
    fun at(cues: List<Cue>, ms: Long): List<Cue> = cues.filter { ms >= it.startMs && ms < it.endMs }
}
