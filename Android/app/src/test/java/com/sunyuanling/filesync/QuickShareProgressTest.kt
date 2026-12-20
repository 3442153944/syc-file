package com.sunyuanling.filesync

import com.sunyuanling.filesync.util.UploadStaging
import com.sunyuanling.filesync.share.ShareTask
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class QuickShareProgressTest {
    @get:Rule val temporary = TemporaryFolder()

    @Test fun stagingReportsBytesBeforeCompletion() {
        val bytes = ByteArray(600001)
        val samples = mutableListOf<Long>()
        UploadStaging.copy(temporary.root, "test.bin", bytes.inputStream(), onCopied = { samples.add(it) })
        assertTrue(samples.size > 1)
        assertTrue(samples.zipWithNext().all { it.second > it.first })
        assertEquals(bytes.size.toLong(), samples.last())
        val task = ShareTask("1", "test.bin", "", 0, 1L, "test", state = "正在暂存")
        assertTrue(task.running)
        assertNull(task.percent)
        assertEquals(37, task.copy(sent = 37, size = 100).percent)
    }
}
