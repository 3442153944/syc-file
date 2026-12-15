package com.sunyuanling.filesync

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class RootKeepAliveScriptsTest {
    @Test fun moduleHasOnlyManualSettingsAction() {
        val dir = File("../ksu-module")
        val files = dir.walkTopDown().filter { it.isFile && (it.extension == "sh" || it.extension == "rc") }
            .map { it.relativeTo(dir).path }.toList()
        assertEquals(listOf("action.sh"), files)
        val action = File(dir, "action.sh").readText()
        assertTrue(action.contains("OPEN_SYNC_SETTINGS"))
        assertFalse(action.contains("unstop"))
        assertFalse(action.contains("kill "))
    }
}
