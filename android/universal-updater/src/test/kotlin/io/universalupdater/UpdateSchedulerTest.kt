package io.universalupdater

import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import io.universalupdater.config.CheckScheduleConfig
import io.universalupdater.config.DuplicateWorkPolicy
import io.universalupdater.config.UpdateNetworkType
import io.universalupdater.scheduling.UpdateScheduler
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateSchedulerTest {

    @Test
    fun clampsIntervalsBelowWorkManagerMinimum() {
        val config = CheckScheduleConfig(intervalMinutes = 5L)
        assertEquals(CheckScheduleConfig.MIN_WORK_INTERVAL_MINUTES, config.effectiveIntervalMinutes)
    }

    @Test
    fun mapsDuplicateWorkPoliciesToPreventDuplicates() {
        assertEquals(
            ExistingPeriodicWorkPolicy.KEEP,
            UpdateScheduler.toWorkPolicy(DuplicateWorkPolicy.KEEP),
        )
        assertEquals(
            ExistingPeriodicWorkPolicy.UPDATE,
            UpdateScheduler.toWorkPolicy(DuplicateWorkPolicy.UPDATE),
        )
    }

    @Test
    fun appliesNetworkBatteryAndStorageConstraints() {
        val unmeteredRequest = UpdateScheduler.buildPeriodicRequest(
            CheckScheduleConfig(
                intervalMinutes = 60L,
                networkType = UpdateNetworkType.UNMETERED,
                requiresBatteryNotLow = true,
                requiresStorageNotLow = true,
                requiresCharging = true,
            ),
        )
        val constraints = unmeteredRequest.workSpec.constraints
        assertEquals(NetworkType.UNMETERED, constraints.requiredNetworkType)
        assertTrue(constraints.requiresBatteryNotLow())
        assertTrue(constraints.requiresStorageNotLow())
        assertTrue(constraints.requiresCharging())
        assertTrue(unmeteredRequest.tags.contains(UpdateScheduler.PERIODIC_CHECK_WORK_NAME))

        val roamingRequest = UpdateScheduler.buildPeriodicRequest(
            CheckScheduleConfig(networkType = UpdateNetworkType.NOT_ROAMING),
        )
        assertEquals(NetworkType.NOT_ROAMING, roamingRequest.workSpec.constraints.requiredNetworkType)
    }
}
