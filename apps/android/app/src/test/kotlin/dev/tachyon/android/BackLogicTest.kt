package dev.tachyon.android

import dev.tachyon.android.data.BackLogic
import dev.tachyon.android.data.BackStep
import org.junit.Assert.assertEquals
import org.junit.Test

class BackLogicTest {
    private fun step(menu: Boolean = false, vote: Boolean = false, prompt: Boolean = false, tv: Boolean = true, controls: Boolean = false, playing: Boolean = true) =
        BackLogic.step(menu, vote, prompt, tv, controls, playing)

    @Test fun anOpenMenuClosesFirstWhateverElseShows() {
        assertEquals(BackStep.CloseMenu, step(menu = true, controls = true))
        assertEquals(BackStep.CloseMenu, step(menu = true, vote = true, prompt = true, controls = true, playing = false))
        assertEquals(BackStep.CloseMenu, step(menu = true, tv = false))
    }

    @Test fun thenTheControlsHideOnATvThatIsPlaying() {
        assertEquals(BackStep.HideControls, step(controls = true))
        assertEquals(BackStep.Leave, step(controls = true, playing = false)) // paused: Back leaves
        assertEquals(BackStep.Leave, step(controls = true, tv = false))      // phones minimise or leave
    }

    @Test fun thenItLeaves() {
        assertEquals(BackStep.Leave, step())
    }

    @Test fun theUpdateVoteAndTheLonePromptComeBeforeLeaving() {
        assertEquals(BackStep.LeaveUpdateVote, step(vote = true))
        assertEquals(BackStep.DismissPrompt, step(prompt = true))
    }
}
