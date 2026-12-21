package dev.tachyon.android.local

/** What a file's path says it is. Names are a guess, so anything unsure stays "video" or "track". */
object Kind {
    const val MOVIE = "movie"
    const val EPISODE = "episode"
    const val TRACK = "track"
    /** A video whose name says nothing (home videos, clips). */
    const val VIDEO = "video"
}

data class ParsedName(
    val kind: String,
    val title: String,
    val year: Int? = null,
    val show: String? = null,
    val season: Int? = null,
    val episode: Int? = null,
    val artist: String? = null,
    val album: String? = null,
    val track: Int? = null,
    val disc: Int? = null,
)

/**
 * Works out title, season, episode, album and so on from where a file is and what it is called, for
 * libraries with no server to ask. Conservative on purpose: when the name doesn't say, it says less
 * rather than something wrong. The same rules (and test cases) are used on every platform.
 */
object LocalNames {
    val videoExt = setOf("mkv", "mp4", "m4v", "mov", "avi", "webm", "ts", "m2ts", "mts", "wmv", "mpg", "mpeg", "flv", "3gp", "ogv")
    val audioExt = setOf("mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "wma", "aiff", "aif", "alac", "ape")
    val imageExt = setOf("jpg", "jpeg", "png", "webp")
    val subtitleExt = setOf("srt", "vtt", "ass", "ssa", "sub")

    /** Poster file names, best first (without the extension). */
    val posterNames = listOf("poster", "folder", "cover", "front", "movie", "albumart", "thumb")

    fun extension(name: String): String = name.substringAfterLast('.', "").lowercase()
    fun isVideo(name: String) = extension(name) in videoExt
    fun isAudio(name: String) = extension(name) in audioExt

    /** Words that end the title in a release name ("Show.Name.S01E02.1080p.WEB-DL.x265-GRP"). */
    private val junk = Regex(
        "^(480p|576p|720p|1080p|1080i|2160p|4k|uhd|hdr|hdr10|dv|x264|x265|h264|h265|hevc|avc|xvid|divx|bluray|blu-ray|bdrip|brrip|" +
            "webrip|web-dl|webdl|web|hdtv|dvdrip|dvd|remux|proper|repack|extended|unrated|aac|ac3|eac3|dts|ddp5|truehd|atmos|10bit|multi|internal)$",
        RegexOption.IGNORE_CASE,
    )
    private val year = Regex("^[(\\[]?((?:19|20)\\d\\d)[)\\]]?$")
    private val sxe = Regex("(?i)\\bS(\\d{1,2})[ ._-]?E(\\d{1,3})(?:[ ._-]?E\\d{1,3})*\\b")
    private val nxm = Regex("(?i)\\b(\\d{1,2})x(\\d{2,3})\\b")
    private val seasonDir = Regex("(?i)^(?:season|series|staffel|saison|temporada)[ ._-]*(\\d{1,2})$|^S(\\d{1,2})$")
    private val trackPrefix = Regex("^(?:(\\d{1,2})[-.](\\d{1,3})|(\\d{1,3}))(?:\\s*[-.)]\\s*|\\s+)(.+)$")
    private val episodePrefix = Regex("(?i)^(?:(?:episode|ep|e)[ ._-]*)?(\\d{1,3})(?:\\s*[-.)]\\s*|\\s+)(.+)$|^(?:episode|ep|e)[ ._-]*(\\d{1,3})$")

    /** Dots and underscores to spaces (not the dot in "Mr. Robot"), then tidy the spaces. */
    fun clean(raw: String): String {
        var s = raw.replace('_', ' ')
        // dots between letters/digits with no space around them are separators
        s = Regex("(?<=\\S)\\.(?=\\S)").replace(s, " ")
        return s.replace(Regex("\\s+"), " ").trim(' ', '-', '.', ' ')
    }

    /** The title part of a name: cut at the first year or release word, drop trailing "-GROUP". */
    private fun titleOf(raw: String): Pair<String, Int?> {
        val words = clean(raw).split(' ').filter { it.isNotEmpty() }
        var end = words.size
        for ((i, w) in words.withIndex()) {
            if (i > 0 && (junk.matches(w) || junk.matches(w.substringBefore('-')))) { end = i; break }
        }
        // the last year before the release words: "Blade Runner 2049 (2017)" is 2017
        var yearAt = -1
        for (i in 1 until end) if (year.matches(words[i])) yearAt = i
        if (yearAt < 0) return clean(words.take(end).joinToString(" ")) to null
        return clean(words.take(yearAt).joinToString(" ")) to year.matchEntire(words[yearAt])!!.groupValues[1].toInt()
    }

    private fun seasonOfDir(name: String): Int? {
        val t = clean(name)
        if (t.equals("specials", true)) return 0
        val m = seasonDir.matchEntire(t) ?: return null
        return (m.groupValues[1].ifEmpty { m.groupValues[2] }).toInt()
    }

    private fun stripYear(s: String): Pair<String, Int?> {
        val m = Regex("^(.*?)\\s*[(\\[]((?:19|20)\\d\\d)[)\\]]\\s*$").matchEntire(s.trim())
        return if (m != null) clean(m.groupValues[1]) to m.groupValues[2].toInt() else s.trim() to null
    }

    /** [dirs] are the folders from the library root down to the file; [fileName] includes the extension. */
    fun parse(dirs: List<String>, fileName: String): ParsedName {
        val base = fileName.substringBeforeLast('.', fileName)
        return if (isAudio(fileName)) parseTrack(dirs, base) else parseVideo(dirs, base)
    }

    private fun parseTrack(dirs: List<String>, base: String): ParsedName {
        var title = clean(base)
        var track: Int? = null
        var disc: Int? = null
        trackPrefix.matchEntire(title)?.let { m ->
            if (m.groupValues[1].isNotEmpty()) { disc = m.groupValues[1].toInt(); track = m.groupValues[2].toInt() }
            else track = m.groupValues[3].toInt()
            title = clean(m.groupValues[4])
        }
        var albumDir = dirs.lastOrNull()
        var artistDir = dirs.getOrNull(dirs.size - 2)
        // Artist/Album/Disc 1/track.flac: step over the disc folder
        if (albumDir != null && Regex("(?i)^(?:disc|cd|disk)[ ._-]*\\d+$").matches(clean(albumDir))) {
            val d = Regex("\\d+").find(albumDir)!!.value.toInt()
            if (disc == null) disc = d
            albumDir = artistDir
            artistDir = dirs.getOrNull(dirs.size - 3)
        }
        val album = albumDir?.let { stripYear(clean(it)).first }?.ifEmpty { null }
        val year = albumDir?.let { stripYear(clean(it)).second }
        // "Artist - Title" in the file name when there is no track number and no artist folder
        var artist = artistDir?.let { clean(it) }?.ifEmpty { null }
        if (track == null && artist == null && " - " in title) {
            artist = title.substringBefore(" - ").trim().ifEmpty { null }
            title = title.substringAfter(" - ").trim()
        }
        return ParsedName(Kind.TRACK, title.ifEmpty { clean(base) }, year = year, artist = artist, album = album, track = track, disc = disc)
    }

    private fun parseVideo(dirs: List<String>, base: String): ParsedName {
        val name = clean(base)
        val seasonFromDir = dirs.lastOrNull()?.let { seasonOfDir(it) }
        // folder that names the show: above the "Season N" folder, or the file's own folder
        val showDir = when {
            seasonFromDir != null -> dirs.getOrNull(dirs.size - 2)
            else -> dirs.lastOrNull()
        }

        val m = sxe.find(name)?.let { Triple(it, it.groupValues[1].toInt(), it.groupValues[2].toInt()) }
            ?: nxm.find(name)?.let { Triple(it, it.groupValues[1].toInt(), it.groupValues[2].toInt()) }
        if (m != null) {
            val (hit, season, episode) = m
            val before = titleOf(name.substring(0, hit.range.first)).first
            val after = titleOf(name.substring(hit.range.last + 1)).first
            val show = before.ifEmpty { showDir?.let { titleOf(it).first } ?: "" }.ifEmpty { null }
            return ParsedName(Kind.EPISODE, after.ifEmpty { "Episode $episode" }, show = show, season = season, episode = episode)
        }
        // Show/Season 2/05 - Title.mkv
        if (seasonFromDir != null) {
            val e = episodePrefix.matchEntire(name)
            val ep = e?.let { (it.groupValues[1].ifEmpty { it.groupValues[3] }).toIntOrNull() }
            val show = showDir?.let { titleOf(it).first }?.ifEmpty { null }
            if (ep != null) {
                val t = titleOf(e.groupValues[2]).first
                return ParsedName(Kind.EPISODE, t.ifEmpty { "Episode $ep" }, show = show, season = seasonFromDir, episode = ep)
            }
        }
        val (t, y) = titleOf(name)
        // a movie has a year in its name or in its folder ("Movie (2019)/movie.mkv")
        val dirYear = dirs.lastOrNull()?.let { stripYear(clean(it)).second }
        if (y != null) return ParsedName(Kind.MOVIE, t, year = y)
        if (dirYear != null) {
            val folderTitle = stripYear(clean(dirs.last())).first
            return ParsedName(Kind.MOVIE, folderTitle.ifEmpty { t }, year = dirYear)
        }
        return ParsedName(Kind.VIDEO, t.ifEmpty { name })
    }
}
