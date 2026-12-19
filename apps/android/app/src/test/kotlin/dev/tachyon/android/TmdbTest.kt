package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

/** The full page for a title the library doesn't have: the server's JSON and the words built from it. */
class TmdbTest {
    private val json = TachyonJson

    private val full = """
        {"mediaType":"tv","tmdbId":1399,"titleId":null,"title":"Severance","originalTitle":null,"year":2022,
         "overview":"Mark leads a team.","genres":["Drama","Sci-Fi"],"runtimeMs":3000000,"firstAired":"2022-02-18","lastAired":null,
         "seasonCount":2,"episodeCount":19,"rating":8.4,"ratings":{"tmdb":8.4},"certifications":{"US":"TV-MA","GB":"15"},
         "keywords":["office"],"poster":"https://image.tmdb.org/t/p/w500/p.jpg","backdrop":"https://image.tmdb.org/t/p/w1280/b.jpg","logo":null,
         "cast":[{"personId":null,"name":"Adam Scott","photo":"https://image.tmdb.org/t/p/w185/a.jpg","character":"Mark","job":null}],
         "crew":[{"name":"Ben Stiller","photo":null,"job":"Director"}],
         "trailers":[{"key":"abc123","name":"Official Trailer","type":"Trailer"}],
         "facts":{"tagline":"Work is a mystery","status":"Returning Series","networks":["Apple TV+"],"studios":["Fifth Season"],
                  "originalLanguage":"en","spokenLanguages":["en","de"],"countries":["US"],"imdbId":"tt11280740","tmdbId":1399},
         "seasons":[{"number":1,"name":"Season 1","overview":null,"airDate":"2022-02-18","episodeCount":9,"poster":null},
                    {"number":2,"name":"Season 2","airDate":"2025-01-17","episodeCount":10}],
         "moreLikeThis":[{"mediaType":"tv","tmdbId":1,"title":"Dark","year":2017,"poster":null,"titleId":"t9"},
                         {"mediaType":"tv","tmdbId":2,"title":"Lost","year":null,"poster":null,"titleId":null}]}
    """.trimIndent()

    @Test fun decodesTheWholePage() {
        val t = json.decodeFromString(TmdbTitle.serializer(), full)
        assertTrue(t.isShow); assertNull(t.titleId); assertEquals(1399L, t.tmdbId)
        assertEquals(listOf("Drama", "Sci-Fi"), t.genres); assertEquals(8.4, t.rating!!, 0.001); assertEquals(8.4, t.ratings!!.tmdb!!, 0.001)
        assertEquals("TV-MA", t.certifications["US"])
        assertEquals("Adam Scott", t.cast.single().name); assertEquals("Mark", t.cast.single().character)
        assertEquals("Director", t.crew.single().job); assertNull(t.crew.single().photo)
        assertEquals("abc123", t.trailers.single().key)
        assertEquals("Work is a mystery", t.facts.tagline); assertEquals(listOf("en", "de"), t.facts.spokenLanguages); assertEquals("tt11280740", t.facts.imdbId)
        assertEquals(listOf(1, 2), t.seasons.map { it.number }); assertEquals(10, t.seasons[1].episodeCount); assertNull(t.seasons[1].overview)
        assertEquals("t9", t.moreLikeThis[0].titleId); assertNull(t.moreLikeThis[1].year)
    }

    @Test fun decodesWhenOptionalKeysAreMissing() {
        val t = json.decodeFromString(TmdbTitle.serializer(), """{"mediaType":"movie","tmdbId":603,"title":"The Matrix"}""")
        assertFalse(t.isShow)
        assertTrue(t.genres.isEmpty() && t.cast.isEmpty() && t.crew.isEmpty() && t.trailers.isEmpty() && t.seasons.isEmpty() && t.moreLikeThis.isEmpty())
        assertTrue(t.certifications.isEmpty())
        assertNull(t.rating); assertNull(t.backdrop); assertNull(t.titleId)
        assertEquals(TitleFacts(), t.facts)
    }

    @Test fun aLibraryTitleDecodesItsAgeRatingAndWorksWithoutOne() {
        val withCert = json.decodeFromString(dev.tachyon.android.data.TitleDetail.serializer(), """{"id":"1","title":"Heat","certifications":{"US":"R","GB":"18"}}""")
        assertEquals("R", TmdbLogic.certification(withCert.certifications, "AU"))
        assertEquals("18", TmdbLogic.certification(withCert.certifications, "GB"))
        val without = json.decodeFromString(dev.tachyon.android.data.TitleDetail.serializer(), """{"id":"1","title":"Heat"}""")
        assertNull(TmdbLogic.certification(without.certifications))
    }

    @Test fun libraryHitCarriesTitleId() {
        val t = json.decodeFromString(TmdbTitle.serializer(), """{"mediaType":"movie","tmdbId":603,"titleId":"m77","title":"The Matrix"}""")
        assertEquals("m77", t.titleId)
    }

    @Test fun asChartItemFeedsRequestsAndTheList() {
        val t = json.decodeFromString(TmdbTitle.serializer(), full)
        val item = t.asChartItem(requested = "others", wanted = true)
        assertEquals("tv", item.mediaType); assertEquals(1399L, item.tmdbId); assertEquals("Severance", item.title)
        assertEquals(2022, item.year); assertEquals("others", item.requested); assertTrue(item.wanted)
        assertEquals("Request all seasons", ChartRequestState.of(t.asChartItem()).primary)
    }

    @Test fun titleDetailFacts() {
        val d = json.decodeFromString(TitleDetail.serializer(), """{"id":"m1","kind":"movie","title":"Heat","facts":{"tagline":"A Los Angeles crime saga","networks":[],"studios":["Regency"],"originalLanguage":"en","countries":["US"],"imdbId":"tt0113277","tmdbId":949}}""")
        assertEquals("A Los Angeles crime saga", d.facts.tagline); assertEquals(listOf("Regency"), d.facts.studios)
        assertNull(d.facts.status); assertTrue(d.facts.spokenLanguages.isEmpty()); assertEquals(949L, d.facts.tmdbId)
        // an older server has no facts at all
        val old = json.decodeFromString(TitleDetail.serializer(), """{"id":"m1","kind":"movie","title":"Heat"}""")
        assertEquals(TitleFacts(), old.facts)
    }

    @Test fun showSeasonsReportWithEpisodes() {
        val r = json.decodeFromString(
            MissingReport.serializer(),
            """{"tmdbId":1399,"seasons":[{"number":1,"name":"Season 1","airDate":"2022-02-18","episodeCount":2,"haveCount":0,"wholeSeasonMissing":true,
                "missing":[{"episode":1,"name":"Good News","airDate":"2022-02-18","still":"https://image.tmdb.org/t/p/w300/s.jpg"},{"episode":2,"name":null,"airDate":null,"still":null}]}],
               "upcoming":null,"upcomingSeasons":[{"number":2,"name":null,"airDate":null,"announced":false}],
               "requested":{"all":false,"seasons":[3],"episodes":[{"season":1,"episode":2}]}}""",
        )
        val s = r.seasons.single()
        assertEquals(listOf(1, 2), s.missing.map { it.episode }); assertNull(s.missing[1].name)
        assertTrue(r.isEpisodeRequested(1, 2)); assertFalse(r.isEpisodeRequested(1, 1))
        assertTrue(r.isEpisodeRequested(3, 5)); assertTrue(r.isRequested(3)); assertFalse(r.isRequested(1))
        // the library page's report has no episodes or stills in it
        val old = json.decodeFromString(MissingReport.serializer(), """{"tmdbId":5,"seasons":[{"number":1,"episodeCount":3}],"requested":{"all":true}}""")
        assertTrue(old.seasons.single().missing.isEmpty()); assertTrue(old.isEpisodeRequested(1, 1))
    }

    @Test fun requestBodyNamesEpisodes() {
        assertEquals(
            """{"mediaType":"tv","tmdbId":1399,"episodes":[{"season":1,"episode":2}]}""",
            json.encodeToString(CreateRequestBody.serializer(), CreateRequestBody("tv", 1399, episodes = listOf(EpisodeRef(1, 2)))),
        )
        assertEquals(
            """{"mediaType":"tv","tmdbId":1399,"seasons":[2]}""",
            json.encodeToString(CreateRequestBody.serializer(), CreateRequestBody("tv", 1399, seasons = listOf(2))),
        )
    }

    @Test fun requestsForATitle() {
        val r = json.decodeFromString(
            TitleRequests.serializer(),
            """{"items":[{"id":"1","status":"pending","lifecycle":"waiting","mine":false,"requestedBy":null,"seasons":[1],"episodes":null,"createdAt":"2026-01-01T00:00:00Z","canDecide":false},
                        {"id":"2","status":"approved","mine":true,"seasons":null,"episodes":null}],"canManage":false}""",
        )
        assertEquals(2, r.items.size)
        assertFalse(r.items[0].wholeTitle); assertTrue(r.items[1].wholeTitle)
        // a show: only a request for all of it counts for the whole title
        assertEquals("mine", TmdbLogic.requestedBy(r.items, isShow = true))
        assertNull(TmdbLogic.requestedBy(r.items.take(1), isShow = true))
        assertEquals("others", TmdbLogic.requestedBy(r.items.take(1), isShow = false))
        assertNull(TmdbLogic.requestedBy(emptyList(), isShow = false))
        assertNull(TmdbLogic.requestedBy(listOf(TitleRequest(status = "declined", mine = true)), isShow = false))
        val episode = TitleRequest(mine = true, episodes = listOf(EpisodeRef(1, 1)))
        assertFalse(episode.wholeTitle)
    }

    @Test fun certificationPrefersYourCountry() {
        val certs = mapOf("US" to "TV-MA", "GB" to "15", "DE" to "16")
        assertEquals("16", TmdbLogic.certification(certs, "de"))
        assertEquals("TV-MA", TmdbLogic.certification(certs, "FR"))
        assertEquals("15", TmdbLogic.certification(mapOf("GB" to "15", "FR" to "12"), ""))
        assertEquals("12", TmdbLogic.certification(mapOf("FR" to "12"), "US"))
        assertNull(TmdbLogic.certification(emptyMap(), "US"))
        assertNull(TmdbLogic.certification(mapOf("US" to ""), "US"))
    }

    @Test fun languageAndCountryNames() {
        assertEquals("English", TmdbLogic.languageName("en", Locale.ENGLISH))
        assertEquals("German", TmdbLogic.languageName("de", Locale.ENGLISH))
        assertEquals("United States", TmdbLogic.countryName("US", Locale.ENGLISH))
        assertEquals("Germany", TmdbLogic.countryName("de", Locale.ENGLISH))
        // not a code the JVM knows: shown as given
        assertEquals("XX", TmdbLogic.languageName("xx", Locale.ENGLISH).uppercase())
        assertEquals("ZZZZ", TmdbLogic.countryName("zzzz", Locale.ENGLISH))
    }

    @Test fun factRowsReadInOrderAndSkipTheEmpty() {
        val f = TitleFacts(status = "Ended", networks = listOf("HBO", "Max"), originalLanguage = "en", spokenLanguages = listOf("en", "de"), countries = listOf("US"))
        assertEquals(
            listOf("Status" to "Ended", "Network" to "HBO, Max", "Original language" to "English", "Spoken languages" to "English, German", "Country" to "United States"),
            TmdbLogic.factRows(f, Locale.ENGLISH),
        )
        assertTrue(TmdbLogic.factRows(TitleFacts(), Locale.ENGLISH).isEmpty())
        assertEquals(listOf("Studio" to "A24"), TmdbLogic.factRows(TitleFacts(studios = listOf("A24"), status = " "), Locale.ENGLISH))
    }

    @Test fun smallWords() {
        assertEquals("https://www.imdb.com/title/tt0133093/", TmdbLogic.imdbUrl("tt0133093"))
        assertEquals("Season 3", TmdbLogic.seasonName(TmdbSeason(number = 3)))
        assertEquals("Specials plus", TmdbLogic.seasonName(TmdbSeason(number = 0, name = "Specials plus")))
        assertEquals("Season 4", TmdbLogic.seasonName(TmdbSeason(number = 4, name = " ")))
        assertEquals("1 episode", TmdbLogic.episodes(1)); assertEquals("10 episodes", TmdbLogic.episodes(10))
    }
}
