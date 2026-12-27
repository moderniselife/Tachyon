package dev.tachyon.android.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/** The navigation's line icons (docs/design.md: 22 px, 1.9 stroke), the same on every platform. */
object TIcons {
    private fun icon(name: String, vararg paths: String, fill: Boolean = false): ImageVector {
        val b = ImageVector.Builder(name = name, defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        for (p in paths) {
            b.addPath(
                pathData = PathParser().parsePathString(p).toNodes(),
                fill = if (fill) SolidColor(Color.White) else null,
                stroke = if (fill) null else SolidColor(Color.White),
                strokeLineWidth = 1.9f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }
        return b.build()
    }

    val Heart = icon("heart", "M12 20s-7-4.4-7-10a4 4 0 017-2.6A4 4 0 0119 10c0 5.6-7 10-7 10z")
    val Home = icon("home", "M4 11l8-7 8 7v9h-5v-6H9v6H4z")
    val Live = icon("live", "M5 6h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z", "M8 2l4 4 4-4")
    val Hot = icon("hot", "M12 3c1 4 5 5 5 10a5 5 0 0 1-10 0c0-3 2-4 2-6 1 1 2 2 3 2 0-2-1-4 0-6z")
    val Mine = icon("mine", "M12 4a4 4 0 1 1 0 8a4 4 0 1 1 0-8z", "M4 21c1-4 4-6 8-6s7 2 8 6")
    val Search = icon("search", "M11 4a7 7 0 1 1 0 14a7 7 0 1 1 0-14z", "M20 20l-4-4")
    val Chevron = icon("chevron", "M9 6l6 6-6 6")
    val Back = icon("back", "M15 5l-7 7 7 7")
    val Down = icon("down", "M6 9l6 6 6-6")
    val Download = icon("download", "M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 20h14")
    val Settings = icon("settings", "M12 9a3 3 0 1 1 0 6a3 3 0 1 1 0-6z", "M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2")
    val Play = icon("play", "M7 5l12 7-12 7z", fill = true)
    val Plus = icon("plus", "M12 5v14M5 12h14")
    val Check = icon("check", "M5 12.5l4.5 4.5L19 7.5")
    val Info = icon("info", "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18z", "M12 11v6", "M12 7.5v.5")
    val Bell = icon("bell", "M6 17V11a6 6 0 1 1 12 0v6l1.5 2h-15z", "M10 21h4")

    // One icon per library kind, the same drawings as the web app's Browse menu (Icons.tsx).
    val Film = icon("film", "M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M8 4v16M16 4v16M4 9h4M4 15h4M16 9h4M16 15h4")
    val Tv = icon("tv", "M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z", "M8 21h8M12 17v4")
    val Music = icon("music", "M9 18V5l11-2v13", "M6.5 15.5a2.5 2.5 0 1 1 0 5a2.5 2.5 0 1 1 0-5z", "M17.5 13.5a2.5 2.5 0 1 1 0 5a2.5 2.5 0 1 1 0-5z")
    val Image = icon("image", "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M9 8.2a1.8 1.8 0 1 1 0 3.6a1.8 1.8 0 1 1 0-3.6z", "M21 16l-5-5-8 9")
    val Book = icon("book", "M4 5a2 2 0 0 1 2-2h13v16H6a2 2 0 0 0-2 2z", "M4 21V5M8 7h7")
    val Course = icon("course", "M2 9l10-5 10 5-10 5z", "M6 11.2V16c0 1.4 2.7 3 6 3s6-1.6 6-3v-4.8M22 9v6")
    val Radio = icon("radio", "M12 10a2 2 0 1 1 0 4a2 2 0 0 1 0-4z", "M7.8 7.8a6 6 0 0 0 0 8.4M16.2 7.8a6 6 0 0 1 0 8.4M4.9 4.9a10 10 0 0 0 0 14.2M19.1 4.9a10 10 0 0 1 0 14.2")

    /** The icon for a library's kind, as the web app picks it; null for a kind with no icon (the server may add new ones). */
    fun forLibraryKind(kind: String): ImageVector? = when (kind) {
        "movies" -> Film
        "shows", "anime" -> Tv
        "music" -> Music
        "photos" -> Image
        "books" -> Book
        "courses" -> Course
        "live" -> Radio
        else -> null
    }
}
