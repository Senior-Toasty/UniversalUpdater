package io.universalupdater

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class AbiPackagingContractTest {

    @Test
    fun jniBuildScriptAndGradleAbiFiltersMatchExactly() {
        val cwd = File(System.getProperty("user.dir") ?: ".")
        val repoRoot = generateSequence(cwd) { it.parentFile }
            .firstOrNull { File(it, "scripts/build-android-jni.sh").isFile }
            ?: cwd

        val scriptText = File(repoRoot, "scripts/build-android-jni.sh").readText()
        val gradleText = File(repoRoot, "android/universal-updater/build.gradle.kts").readText()

        val scriptAbis = Regex("""-t\s+([a-zA-Z0-9_-]+)""")
            .findAll(scriptText)
            .map { it.groupValues[1] }
            .toSet()

        val filterMatch = Regex("""abiFilters\s*\+=\s*listOf\(([^)]+)\)""")
            .find(gradleText)
            ?.groupValues
            ?.get(1)
            .orEmpty()
        val gradleAbis = Regex(""""([^"]+)"""")
            .findAll(filterMatch)
            .map { it.groupValues[1] }
            .toSet()

        assertTrue("expected non-empty ABI list in build-android-jni.sh", scriptAbis.isNotEmpty())
        assertEquals(scriptAbis, gradleAbis)
        assertTrue(gradleText.contains("useLegacyPackaging = false"))
        assertTrue(gradleText.contains("""consumerProguardFiles("consumer-rules.pro")"""))
    }
}
