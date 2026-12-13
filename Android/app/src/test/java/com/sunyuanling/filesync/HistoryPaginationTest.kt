package com.sunyuanling.filesync

import com.sunyuanling.filesync.api.file.DownloadHistoryParams
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class HistoryPaginationTest {
    @Test fun firstPageIncludesBothFieldsWhenDefaultsAreOmitted() {
        for (size in listOf(5, 10, 20)) {
            val payload = Json.encodeToJsonElement(DownloadHistoryParams.serializer(),
                DownloadHistoryParams(pageNum = 1, pageSize = size)).jsonObject
            assertEquals(1, payload.getValue("pageNum").jsonPrimitive.int)
            assertEquals(size, payload.getValue("pageSize").jsonPrimitive.int)
        }
    }
}
