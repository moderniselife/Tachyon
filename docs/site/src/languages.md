# Hiding other-language titles

Libraries pulled from many places often hold copies that are dubbed into a language nobody at home speaks. Tachyon can hide those titles, so browsing, search and home only show what you can watch, and can then help you find an English copy.

This is off until you turn it on, and nothing changes until you do. Only admins see it: **Admin, Languages**.

## Turn it on

On **Admin, Languages**, in **Hide titles that aren't in my languages**, switch the toggle on. Tachyon checks your library in the background and shows how far it has got ("Checking your library... 1,200 left"), then how many titles it hides.

A movie, show or episode is hidden when none of its copies has an audio track in one of your wanted languages. A file with several audio tracks (a MULTi release) is fine as long as one of them is wanted.

Hiding is kept up to date as you go. A new scan, a new copy or a probe re-checks the titles it touches. **Re-check now** runs the whole library again, which is useful after changing rules. It is greyed out while a check is running.

## Wanted languages

The wanted languages are under **Settings** further down the page, in **Wanted audio languages**. A copy needs an audio track in one of them. A title's own original language is always fine too, so a Korean drama in Korean is not treated as a dub. Pick at least one, then **Save**.

## What counts as foreign and what is unknown

Tachyon judges each copy from what it can tell about the audio:

1. If the probed audio tracks name a language, that decides. A wanted language anywhere means the copy is fine. Only unwanted languages means it is **foreign**.
2. A track with no language falls back to the release name: words such as `GER`, `iTA`, `FRENCH` or `VOSTFR`.
3. If that is still not enough, the title's original language is used when it is a wanted one.
4. A MULTi or dual-audio release with no track list proves nothing either way.

A movie or episode is hidden only when every copy is foreign. If none is wanted but at least one cannot be told, the title is **unknown**: it stays visible and is listed for you to review, because Tachyon would rather show something than hide it by mistake. A copy that is foreign also stops being the default version of a title that has others.

A show or season is hidden when everything playable below it is hidden.

## Rules

Under **Hiding rules**:

- **Anime**: anime is a title in an Anime library, or a Japanese-original animation.
  - **Allow anime in any language** (the default) never hides it.
  - **Only these languages for anime** hides anime without audio in the languages you tick. It starts with Japanese and English.
- **Per library**: a library such as "World cinema" can be set to **Follow the global rule**, **Never hide (exempt)** or **Its own languages**, with its own ticked languages (at least one).
- **When an English copy arrives**: the title is shown again either way. Choose **Keep the foreign copy under "More ways to watch"** or **Hide the foreign copy from the catalog**. The file on its source is never deleted.

Choose **Save rules**.

## Review what is hidden

Once hiding is on, **Not in your language** lists the hidden movies and shows, with what Tachyon found ("German audio") and how many episodes for a show. For each one:

- **Request English** asks for an English copy as a normal request (see [Requests and approvals](requests.html)). It needs a TMDB match.
- **Keep** leaves the title hidden and stops Tachyon suggesting it. It then says "Kept hidden", and **Ask again** undoes that.
- **Mark as fine** shows the title always, whatever its audio. It moves to **Marked as fine**, where **Apply the rules again** reverses it. This works on movies and shows, not single episodes.

**Audio can't be told** lists the unknown titles. They are shown, but you may want to check their audio.

To see hidden titles yourself, switch on **Show hidden languages**. It applies to your admin account in this browser only, and makes the library, search and home include them.

## Hidden titles count as missing

A hidden title counts as missing for requests. On a show's page the missing episodes list includes hidden ones, with a note such as "3 episodes only in German", and a person who can request can ask for the English ones as usual. When an English copy arrives, the next check shows the title again.

The release search also rules out releases in other languages while hiding is on, so requests do not fetch the dub you just hid.

## Wrong-language copies

Hiding is separate from the older **Wrong-language copies** list lower on the page, which finds copies of titles you do have where the audio is in an unwanted language and can search for replacements (**Replace**, **Find another**, **Ignore**). **Scan now** at the top refreshes that list.
