package dev.tachyon.android.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.util.Locale

// Courses: a library of video courses (docs/api.md, "Courses"). A course is stored as a show, its
// sections as seasons and its lessons as episodes, so a lesson plays, resumes and marks done like
// an episode. Unknown keys are ignored and every optional field defaults.

@Serializable
data class CourseCard(
    val id: String,
    val libraryId: String? = null,
    val title: String,
    val instructor: String? = null,
    val category: String? = null,
    val art: Art = Art(),
    val sectionCount: Int = 0,
    val lessonCount: Int = 0,
    val completedLessons: Int = 0,
    /** Whole percent of lessons done; 100 only when all are. */
    val percent: Int = 0,
    val durationMs: Long = 0,
    /** What "Continue course" opens. */
    val continueLessonId: String? = null,
    val completed: Boolean = false,
    val lastPlayedAt: String? = null,
    val addedAt: String? = null,
    /** Playback speed chosen for this course; 1.0 when none. */
    val speed: Double = 1.0,
)

@Serializable
data class CourseContinue(
    val lessonId: String,
    val sectionId: String? = null,
    val sectionTitle: String? = null,
    val title: String = "",
    val index: Int = 0,
    val positionMs: Long? = null,
    val resuming: Boolean = false,
)

@Serializable
data class CourseResource(
    val id: String,
    val name: String,
    /** pdf | archive | code | document | image | subtitle | other */
    val kind: String = "other",
    val mime: String = "",
    val size: Long = 0,
    /** `/api/v1/courses/{courseId}/resources/{id}/file`. */
    val url: String = "",
)

@Serializable
data class CourseLesson(
    val id: String,
    /** Inside its section, from 1. */
    val number: Int = 0,
    /** In the whole course, from 1. */
    val index: Int = 0,
    val title: String,
    val durationMs: Long? = null,
    val positionMs: Long? = null,
    val watched: Boolean = false,
    /** 0..1 for a lesson part-way through. */
    val progress: Double? = null,
    val resources: List<CourseResource> = emptyList(),
)

@Serializable
data class CourseSection(
    val id: String,
    val number: Int = 0,
    val title: String,
    val lessonCount: Int = 0,
    val completedLessons: Int = 0,
    val percent: Int = 0,
    val completed: Boolean = false,
    val durationMs: Long = 0,
    val resources: List<CourseResource> = emptyList(),
    val lessons: List<CourseLesson> = emptyList(),
)

@Serializable
data class CourseDetail(
    val id: String,
    val libraryId: String? = null,
    val title: String,
    val instructor: String? = null,
    val category: String? = null,
    val art: Art = Art(),
    val sectionCount: Int = 0,
    val lessonCount: Int = 0,
    val completedLessons: Int = 0,
    val percent: Int = 0,
    val durationMs: Long = 0,
    val continueLessonId: String? = null,
    val completed: Boolean = false,
    val lastPlayedAt: String? = null,
    val addedAt: String? = null,
    val speed: Double = 1.0,
    val description: String? = null,
    @SerialName("continue") val resume: CourseContinue? = null,
    val sections: List<CourseSection> = emptyList(),
    val resources: List<CourseResource> = emptyList(),
)

@Serializable
data class CourseCategory(val name: String, val count: Int = 0)

@Serializable
data class CourseCategories(val categories: List<CourseCategory> = emptyList())

/** What the Courses screens and the player decide, free of Android types so it can be unit-tested. */
object CourseLogic {
    /** The status chips on the library: the server's `status` value and its label. */
    val statuses = listOf("" to "All", "inprogress" to "In progress", "notstarted" to "Not started", "completed" to "Completed")
    val sorts = listOf("recent" to "Recently added", "lastPlayed" to "Last played", "name" to "Name", "progress" to "Progress")

    /** Speeds a course offers (the server remembers 0.25 to 4; the apps offer 0.5 to 3). */
    val speeds = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f, 2.5f, 3f)

    /** A speed from the server, kept to what a player can do. */
    fun speedOf(raw: Double?): Float {
        val s = raw?.toFloat() ?: return 1f
        return if (s.isNaN() || s < 0.25f || s > 4f) 1f else s
    }

    /** "1×", "1.25×", "Normal" for 1. */
    fun speedLabel(s: Float, normal: Boolean = true): String =
        if (normal && s == 1f) "Normal" else (if (s % 1f == 0f) s.toInt().toString() else trimmed(s)) + "×"

    private fun trimmed(s: Float): String = String.format(Locale.US, "%.2f", s).trimEnd('0').trimEnd('.')

    /** "50% complete", "Not started" or "Completed". */
    fun percentLabel(percent: Int, completed: Boolean = percent >= 100): String = when {
        completed -> "Completed"
        percent <= 0 -> "Not started"
        else -> "$percent% complete"
    }

    /** "2 of 4 lessons" */
    fun lessonsDone(done: Int, total: Int): String = "$done of $total lesson${if (total == 1) "" else "s"}"

    fun fraction(percent: Int): Float = (percent / 100f).coerceIn(0f, 1f)

    /** The percent shown for a count, the way the server rounds it down so 100 only means all. */
    fun percentOf(done: Int, total: Int): Int = if (total <= 0) 0 else ((done.toLong() * 100) / total).toInt().coerceIn(0, 100)

    /** The big button: Start, Continue or, when everything is done, Watch again. */
    fun continueLabel(d: CourseDetail): String = when {
        d.completed -> "Watch again"
        d.resume?.resuming == true || d.completedLessons > 0 -> "Continue course"
        else -> "Start course"
    }

    /** The lesson the big button opens: what the server says, else the first lesson. */
    fun continueLessonId(d: CourseDetail): String? =
        d.resume?.lessonId ?: d.continueLessonId ?: d.sections.firstNotNullOfOrNull { s -> s.lessons.firstOrNull()?.id }

    /** A line under the button: "Next: 3. Borrowing" or "Resume 3. Borrowing". */
    fun continueDetail(d: CourseDetail): String? {
        val c = d.resume ?: return null
        if (c.title.isBlank()) return null
        val name = if (c.index > 0) "${c.index}. ${c.title}" else c.title
        return (if (c.resuming) "Resume " else if (d.completed) "From " else "Next: ") + name
    }

    /** The section holding the lesson to continue with (opened when the page opens); the first when there is none. */
    fun sectionToOpen(d: CourseDetail): String? {
        val lesson = continueLessonId(d)
        return d.sections.firstOrNull { s -> s.lessons.any { it.id == lesson } }?.id ?: d.sections.firstOrNull()?.id
    }

    /** "12:30" style length of a lesson, or null when unknown. */
    fun lessonLength(l: CourseLesson): String? = l.durationMs?.takeIf { it > 0 }?.let { dev.tachyon.android.util.Format.runtime(it) ?: "<1m" }

    /** 0..1 of a lesson part-way through, else null. A lesson that is done shows a tick, not a bar. */
    fun lessonBar(l: CourseLesson): Float? {
        if (l.watched) return null
        val p = l.progress ?: l.positionMs?.let { pos -> l.durationMs?.takeIf { it > 0 }?.let { pos.toDouble() / it } } ?: return null
        return p.toFloat().takeIf { it > 0f }?.coerceIn(0f, 1f)
    }

    /** "3 sections · 24 lessons · 4h 10m" */
    fun summary(sections: Int, lessons: Int, durationMs: Long): String = listOfNotNull(
        "$sections section${if (sections == 1) "" else "s"}".takeIf { sections > 0 },
        "$lessons lesson${if (lessons == 1) "" else "s"}".takeIf { lessons > 0 },
        dev.tachyon.android.util.Format.runtime(durationMs),
    ).joinToString(" · ")

    /** The card's second line: "Ada Lovelace" or the category. */
    fun cardByline(c: CourseCard): String = listOfNotNull(c.instructor?.takeIf { it.isNotBlank() }, c.category?.takeIf { it.isNotBlank() }).joinToString(" · ")

    /** The card's third line: "50% · 4 lessons". */
    fun cardProgress(c: CourseCard): String =
        if (c.completed) "Completed · ${c.lessonCount} lessons"
        else if (c.percent > 0) "${c.percent}% · ${c.lessonCount} lesson${if (c.lessonCount == 1) "" else "s"}"
        else "${c.lessonCount} lesson${if (c.lessonCount == 1) "" else "s"}"

    /** "482 KB", "1.4 MB" */
    fun size(bytes: Long): String = when {
        bytes < 1024 -> "$bytes B"
        bytes < 1024 * 1024 -> "${bytes / 1024} KB"
        bytes < 1024L * 1024 * 1024 -> String.format(Locale.US, "%.1f MB", bytes / 1048576.0)
        else -> String.format(Locale.US, "%.1f GB", bytes / 1073741824.0)
    }

    /** "slides.pdf · 482 KB" */
    fun resourceLine(r: CourseResource): String = if (r.size > 0) "${r.name} · ${size(r.size)}" else r.name

    /** The address of a resource's file on [base] (the server address). */
    fun resourceUrl(base: String, r: CourseResource): String = base.trimEnd('/') + r.url

    /** A name safe for the Downloads folder. */
    fun safeFileName(name: String): String = name.replace(Regex("[\\\\/:*?\"<>|\\u0000-\\u001f]"), "_").trim().ifEmpty { "file" }

    /**
     * A TV has no browser to open a PDF or a zip, so its resources are names only. Phones and tablets
     * download them with the system's download manager.
     */
    fun canOpenFiles(tv: Boolean): Boolean = !tv
}
