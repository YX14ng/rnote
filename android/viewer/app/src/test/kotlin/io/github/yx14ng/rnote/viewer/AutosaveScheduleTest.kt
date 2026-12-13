package io.github.yx14ng.rnote.viewer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** When the open notebook saves itself while it is being edited. */
class AutosaveScheduleTest {
    @Test
    fun itSavesAShortWhileAfterTheLastEdit() {
        val schedule = AutosaveSchedule()
        schedule.edited(1_000)
        schedule.edited(2_000)

        assertEquals(2_000 + AutosaveSchedule.IDLE_MS, schedule.dueAt())
    }

    @Test
    fun writingWithoutPauseStillSavesNowAndThen() {
        val schedule = AutosaveSchedule()
        var now = 0L
        while (now < 10 * AutosaveSchedule.MAX_UNSAVED_MS) {
            schedule.edited(now)
            now += 500
        }

        assertEquals(AutosaveSchedule.MAX_UNSAVED_MS, schedule.dueAt())
    }

    @Test
    fun nothingIsDueOnceSavedUntilTheNextEdit() {
        val schedule = AutosaveSchedule()
        schedule.edited(1_000)

        schedule.saved()

        assertNull(schedule.dueAt())
        schedule.edited(9_000)
        assertEquals(9_000 + AutosaveSchedule.IDLE_MS, schedule.dueAt())
    }

    @Test
    fun aSlowSaveWaitsLongerForAPause() {
        val schedule = AutosaveSchedule()
        schedule.saveTook(3_000)

        schedule.edited(1_000)

        assertEquals(1_000 + 3_000 * AutosaveSchedule.SAVE_COST_FACTOR, schedule.dueAt())
    }

    @Test
    fun aQuickSaveKeepsTheShortWait() {
        val schedule = AutosaveSchedule()
        schedule.saveTook(200)

        schedule.edited(1_000)

        assertEquals(1_000 + AutosaveSchedule.IDLE_MS, schedule.dueAt())
    }

    @Test
    fun aSlowSaveStillSavesWithinTheMinute() {
        val schedule = AutosaveSchedule()
        schedule.saveTook(30_000)

        schedule.edited(1_000)

        assertEquals(1_000 + AutosaveSchedule.MAX_UNSAVED_MS, schedule.dueAt())
    }
}
