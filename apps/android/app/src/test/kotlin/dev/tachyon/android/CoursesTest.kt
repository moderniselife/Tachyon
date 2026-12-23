package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

/** The course models match docs/api.md, "Courses", and the maths behind the screens. */
class CoursesTest {
    private val json = TachyonJson
    private val detail get() = json.decodeFromString(CourseDetail.serializer(), fx("course.json"))

    @Test fun courseDetailDecodes() {
        val d = detail
        assertEquals("Rust for Beginners", d.title)
        assertEquals(50, d.percent); assertEquals(1.25, d.speed, 0.0)
        assertEquals("820", d.resume?.lessonId); assertFalse(d.resume!!.resuming)
        assertEquals(2, d.sections.size)
        val lesson = d.sections[0].lessons[0]
        assertTrue(lesson.watched); assertEquals("slides.pdf", lesson.resources.single().name)
        assertEquals("/api/v1/courses/812/resources/32/file", d.resources.single().url)
        // a lesson with fields the app does not know, and none of the optional ones
        assertEquals(600000L, d.sections[0].lessons[1].durationMs)
        assertNull(d.sections[1].lessons[1].durationMs)
    }

    @Test fun courseListDecodesAndOlderFieldsDefault() {
        val p = json.decodeFromString(Page.serializer(CourseCard.serializer()), fx("courses.json"))
        assertEquals("c2", p.nextCursor)
        assertEquals(2, p.items.size)
        val bare = p.items[1]
        assertEquals(0, bare.percent); assertEquals(1.0, bare.speed, 0.0); assertNull(bare.continueLessonId)
        assertNull(p.items[0].art.poster)
    }

    @Test fun continueButton() {
        val d = detail
        assertEquals("Continue course", CourseLogic.continueLabel(d))
        assertEquals("820", CourseLogic.continueLessonId(d))
        assertEquals("Next: 3. Borrowing", CourseLogic.continueDetail(d))
        assertEquals("Resume 3. Borrowing", CourseLogic.continueDetail(d.copy(resume = d.resume!!.copy(resuming = true))))
        val fresh = d.copy(completedLessons = 0, percent = 0, resume = d.resume!!.copy(lessonId = "814"))
        assertEquals("Start course", CourseLogic.continueLabel(fresh))
        assertEquals("Watch again", CourseLogic.continueLabel(d.copy(completed = true, percent = 100)))
        // no continue block from the server: the first lesson
        assertEquals("814", CourseLogic.continueLessonId(d.copy(resume = null, continueLessonId = null)))
        assertNull(CourseLogic.continueLessonId(d.copy(resume = null, continueLessonId = null, sections = emptyList())))
    }

    @Test fun theSectionWithTheNextLessonOpensFirst() {
        val d = detail
        assertEquals("817", CourseLogic.sectionToOpen(d))
        assertEquals("813", CourseLogic.sectionToOpen(d.copy(resume = null, continueLessonId = null)))
    }

    @Test fun percentsAndLabels() {
        assertEquals(0, CourseLogic.percentOf(0, 0))
        assertEquals(66, CourseLogic.percentOf(2, 3))
        assertEquals(99, CourseLogic.percentOf(99, 100))
        assertEquals(100, CourseLogic.percentOf(3, 3))
        assertEquals("Not started", CourseLogic.percentLabel(0))
        assertEquals("50% complete", CourseLogic.percentLabel(50))
        assertEquals("Completed", CourseLogic.percentLabel(100))
        assertEquals("1 of 1 lesson", CourseLogic.lessonsDone(1, 1))
        assertEquals("2 of 4 lessons", CourseLogic.lessonsDone(2, 4))
        assertEquals(0.5f, CourseLogic.fraction(50), 0f)
        assertEquals(1f, CourseLogic.fraction(250), 0f)
        assertEquals("2 sections \u00B7 4 lessons \u00B7 40m", CourseLogic.summary(2, 4, 2_400_000))
        assertEquals("1 section \u00B7 1 lesson", CourseLogic.summary(1, 1, 0))
    }

    @Test fun lessonsShowATickOrABar() {
        val d = detail
        val done = d.sections[0].lessons[0]
        assertNull(CourseLogic.lessonBar(done))
        assertEquals(0.25f, CourseLogic.lessonBar(d.sections[1].lessons[0])!!, 0.001f)
        // from the position when the server sends no fraction
        assertEquals(0.5f, CourseLogic.lessonBar(CourseLesson("x", title = "t", durationMs = 1000, positionMs = 500))!!, 0.001f)
        assertNull(CourseLogic.lessonBar(d.sections[1].lessons[1]))
        assertEquals("10m", CourseLogic.lessonLength(done)); assertNull(CourseLogic.lessonLength(d.sections[1].lessons[1]))
    }

    @Test fun speeds() {
        assertEquals(1f, CourseLogic.speedOf(null), 0f)
        assertEquals(1.25f, CourseLogic.speedOf(1.25), 0f)
        assertEquals(1f, CourseLogic.speedOf(0.0), 0f)
        assertEquals(1f, CourseLogic.speedOf(9.0), 0f)
        assertEquals("Normal", CourseLogic.speedLabel(1f))
        assertEquals("1\u00D7", CourseLogic.speedLabel(1f, normal = false))
        assertEquals("1.25\u00D7", CourseLogic.speedLabel(1.25f))
        assertEquals("1.5\u00D7", CourseLogic.speedLabel(1.5f))
        assertEquals("3\u00D7", CourseLogic.speedLabel(3f))
        assertEquals(0.5f, CourseLogic.speeds.first(), 0f); assertEquals(3f, CourseLogic.speeds.last(), 0f)
        assertTrue(1f in CourseLogic.speeds)
    }

    @Test fun cardLines() {
        val c = json.decodeFromString(Page.serializer(CourseCard.serializer()), fx("courses.json")).items
        assertEquals("Ada Lovelace \u00B7 Programming", CourseLogic.cardByline(c[0]))
        assertEquals("50% \u00B7 4 lessons", CourseLogic.cardProgress(c[0]))
        assertEquals("", CourseLogic.cardByline(c[1]))
        assertEquals("0 lessons", CourseLogic.cardProgress(c[1]))
        assertEquals("Completed \u00B7 4 lessons", CourseLogic.cardProgress(c[0].copy(completed = true, percent = 100)))
    }

    @Test fun filesAreNamesOnATvAndDownloadsOnAPhone() {
        assertFalse(CourseLogic.canOpenFiles(tv = true))
        assertTrue(CourseLogic.canOpenFiles(tv = false))
        val r = detail.sections[0].lessons[0].resources.single()
        assertEquals("slides.pdf \u00B7 470 KB", CourseLogic.resourceLine(r))
        assertEquals("notes.txt", CourseLogic.resourceLine(CourseResource("1", "notes.txt")))
        assertEquals("https://tachyon.example/api/v1/courses/812/resources/31/file", CourseLogic.resourceUrl("https://tachyon.example/", r))
        assertEquals("1.4 MB", CourseLogic.size(1_500_000)); assertEquals("12 B", CourseLogic.size(12))
        assertEquals("a_b_c.pdf", CourseLogic.safeFileName("a/b:c.pdf")); assertEquals("file", CourseLogic.safeFileName("  "))
    }

    @Test fun pagerCanCarryOnFromASeededPage() {
        val p = Pager<Int> { Page(listOf(3, 4), null) }
        p.seed(listOf(1, 2), "next")
        assertFalse(p.done); assertEquals("next", p.cursor)
        kotlinx.coroutines.runBlocking { p.loadMore() }
        assertEquals(listOf(1, 2, 3, 4), p.items); assertTrue(p.done)
    }
}
