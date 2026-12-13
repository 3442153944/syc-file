package com.sunyuanling.filesync

import com.sunyuanling.filesync.ui.viewModel.files.mapDownloadStatus
import com.sunyuanling.filesync.ui.viewModel.transmission.FileTransferStatus
import org.junit.Assert.*
import org.junit.Test

class DownloadHistoryStatusTest {
    @Test fun historyAloneNeverCreatesALiveTask() {
        for (status in listOf("pending", "downloading", "unconfirmed", "unknown")) {
            val mapped = mapDownloadStatus(status)
            assertEquals(FileTransferStatus.UNCONFIRMED, mapped)
            assertFalse(mapped.isActive)
            assertFalse(mapped.showProgress)
        }
        assertEquals(FileTransferStatus.COMPLETED, mapDownloadStatus("completed"))
        assertEquals(FileTransferStatus.FAILED, mapDownloadStatus("failed"))
        assertEquals(FileTransferStatus.CANCELLED, mapDownloadStatus("cancelled"))
    }
}
