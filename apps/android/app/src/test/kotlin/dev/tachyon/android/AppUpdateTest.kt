package dev.tachyon.android

import dev.tachyon.android.data.AppUpdateLogic
import dev.tachyon.android.data.ReleaseInfo
import dev.tachyon.android.data.ReleaseParse
import dev.tachyon.android.data.UpdateSource
import org.junit.Assert.*
import org.junit.Test

class AppUpdateTest {
    private val base = "https://github.com/moderniselife/Tachyon/releases/download/nightly/"
    private val sum = "4668dc48f7cd83f602c1a933e169407df545539ba71e243fd0d8484d79823e32"
    private val json = """
        {"tag_name":"nightly","assets":[
          {"name":"Tachyon-Android-0.1.272.apk","size":5657031,"digest":"sha256:$sum","browser_download_url":"${base}Tachyon-Android-0.1.272.apk","uploader":{"x":1}},
          {"name":"Tachyon-AndroidTV-0.1.272.apk","size":5657031,"browser_download_url":"${base}Tachyon-AndroidTV-0.1.272.apk"},
          {"name":"Tachyon-FireTV.apk","size":4388303,"browser_download_url":"${base}Tachyon-FireTV.apk"},
          {"name":"Tachyon-Linux-x64.deb","size":1,"browser_download_url":"${base}Tachyon-Linux-x64.deb"}
        ]}
    """.trimIndent()
    private fun release() = (AppUpdateLogic.parseRelease(200, json) as ReleaseParse.Ok).release

    @Test fun buildNumbersAreReadFromVersionNames() {
        assertEquals(272, AppUpdateLogic.buildOf("0.1.272"))
        assertEquals(272, AppUpdateLogic.buildOf("0.1.272-firetv"))
        assertNull(AppUpdateLogic.buildOf("1.0"))
        assertNull(AppUpdateLogic.buildOf(null))
    }

    @Test fun onlyAHigherBuildIsNewer() {
        assertTrue(AppUpdateLogic.isNewer(273, 272))
        assertFalse(AppUpdateLogic.isNewer(272, 272))
        assertFalse(AppUpdateLogic.isNewer(271, 272))
        assertFalse(AppUpdateLogic.isNewer(null, 1))
        // numbers, not text: 1000 is newer than 999
        assertTrue(AppUpdateLogic.isNewer(1000, 999))
    }

    @Test fun phoneGetsTheAndroidFile() {
        val o = AppUpdateLogic.chooseAsset(release(), fireTv = false, tv = false)!!
        assertEquals("Tachyon-Android-0.1.272.apk", o.asset.name)
        assertEquals(272, o.build)
        assertEquals(sum, o.sha256)
    }

    @Test fun androidTvGetsTheTvFile() {
        val o = AppUpdateLogic.chooseAsset(release(), fireTv = false, tv = true)!!
        assertEquals("Tachyon-AndroidTV-0.1.272.apk", o.asset.name)
        assertNull(o.sha256) // no checksum published: the app checks the file itself instead
    }

    @Test fun fireTvGetsItsFileAndTheBuildOfTheSameRun() {
        val o = AppUpdateLogic.chooseAsset(release(), fireTv = true, tv = true)!!
        assertEquals("Tachyon-FireTV.apk", o.asset.name)
        assertEquals(272, o.build)
        assertNull(AppUpdateLogic.newerOffer(release(), fireTv = true, tv = true, running = 272))
        assertNotNull(AppUpdateLogic.newerOffer(release(), fireTv = true, tv = true, running = 100))
    }

    @Test fun noOfferWhenUpToDateOrFileMissing() {
        assertNull(AppUpdateLogic.newerOffer(release(), false, false, 272))
        assertNull(AppUpdateLogic.newerOffer(release(), false, false, 300))
        val noFire = ReleaseInfo(release().assets.filter { it.name != "Tachyon-FireTV.apk" })
        assertNull(AppUpdateLogic.chooseAsset(noFire, fireTv = true, tv = true))
        assertNull(AppUpdateLogic.chooseAsset(ReleaseInfo(), false, false))
    }

    @Test fun filesFromElsewhereAreRefused() {
        val evil = ReleaseInfo(listOf(dev.tachyon.android.data.ReleaseAsset("Tachyon-Android-0.1.999.apk", 1, null, "https://example.com/Tachyon-Android-0.1.999.apk")))
        assertNull(AppUpdateLogic.chooseAsset(evil, false, false))
        assertTrue(UpdateSource.trusts(base + "x.apk"))
    }

    @Test fun badChecksumTextIsIgnored() {
        val o = AppUpdateLogic.chooseAsset(ReleaseInfo(listOf(dev.tachyon.android.data.ReleaseAsset("Tachyon-Android-0.1.5.apk", 1, "md5:abc", base + "Tachyon-Android-0.1.5.apk"))), false, false)!!
        assertNull(o.sha256)
    }

    @Test fun rateLimitedAndGarbledAnswersAreHandled() {
        assertEquals(ReleaseParse.RateLimited, AppUpdateLogic.parseRelease(403, """{"message":"API rate limit exceeded"}"""))
        assertEquals(ReleaseParse.RateLimited, AppUpdateLogic.parseRelease(429, null))
        assertEquals(ReleaseParse.Unreadable, AppUpdateLogic.parseRelease(404, """{"message":"Not Found"}"""))
        assertEquals(ReleaseParse.Unreadable, AppUpdateLogic.parseRelease(200, "<html>oops</html>"))
        assertEquals(ReleaseParse.Unreadable, AppUpdateLogic.parseRelease(200, ""))
        assertEquals(ReleaseParse.Unreadable, AppUpdateLogic.parseRelease(500, json))
        // valid JSON of the wrong shape: no assets, so nothing to offer
        val odd = AppUpdateLogic.parseRelease(200, """{"assets":"nope"}""")
        assertEquals(ReleaseParse.Unreadable, odd)
        val empty = (AppUpdateLogic.parseRelease(200, "{}") as ReleaseParse.Ok).release
        assertNull(AppUpdateLogic.latestBuild(empty))
    }
}
