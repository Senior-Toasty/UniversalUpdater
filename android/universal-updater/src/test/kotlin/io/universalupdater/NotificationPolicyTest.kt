package io.universalupdater

import android.os.Build
import io.universalupdater.notification.UpdateNotificationManager
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationPolicyTest {

    @Test
    fun disabledNotificationsNeverPost() {
        assertFalse(UpdateNotificationManager.canPost(enabled = false, sdkInt = Build.VERSION_CODES.TIRAMISU, permissionGranted = true))
        assertFalse(UpdateNotificationManager.canPost(enabled = false, sdkInt = Build.VERSION_CODES.S, permissionGranted = true))
    }

    @Test
    fun api33RequiresRuntimePermission() {
        assertFalse(UpdateNotificationManager.canPost(enabled = true, sdkInt = Build.VERSION_CODES.TIRAMISU, permissionGranted = false))
        assertTrue(UpdateNotificationManager.canPost(enabled = true, sdkInt = Build.VERSION_CODES.TIRAMISU, permissionGranted = true))
    }

    @Test
    fun preApi33PostsWhenEnabled() {
        assertTrue(UpdateNotificationManager.canPost(enabled = true, sdkInt = Build.VERSION_CODES.S_V2, permissionGranted = false))
    }

    @Test
    fun progressThrottlingSuppressesRapidUpdates() {
        assertFalse(UpdateNotificationManager.shouldEmitProgress(nowMs = 1_200L, lastEmitMs = 1_000L, throttleMs = 750L))
        assertTrue(UpdateNotificationManager.shouldEmitProgress(nowMs = 1_750L, lastEmitMs = 1_000L, throttleMs = 750L))
        assertTrue(UpdateNotificationManager.shouldEmitProgress(nowMs = 1_001L, lastEmitMs = 1_000L, throttleMs = 0L))
    }
}
