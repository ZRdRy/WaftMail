package app.waftmail.features.mailbox

import app.waftmail.core.SyncStatusPayload
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the list says when no new mail is coming. */
class TroubleTest {
    private fun status(id: String, state: String, detail: String = "", needsReview: Boolean = false) =
        SyncStatusPayload(id, state, detail, pendingOpsCount = 0, needsReview = needsReview, needsReauth = false)

    private fun trouble(vararg statuses: SyncStatusPayload, mailboxes: List<String> = listOf("a", "b"), lockedOut: Set<String> = emptySet(), last: Trouble? = null) =
        Trouble.now(mailboxes, lockedOut, statuses.associateBy { it.accountId }, last)

    @Test fun `a mailbox that is locked out says so where it is the only one on show`() {
        assertEquals(Trouble.LockedOut("a"), trouble(mailboxes = listOf("a"), lockedOut = setOf("a")))
        assertNull(trouble(status("a", "error", "登录失败"), lockedOut = setOf("a")))
    }

    @Test fun `what needs a decision comes before what can be tried again`() {
        val failing = status("a", "error", "连接超时")
        assertEquals(Trouble.Undecided("b"), trouble(failing, status("b", "error", "结果未知", needsReview = true)))
        assertEquals(Trouble.Failing("a", "连接超时"), trouble(failing, status("b", "idle", "已同步至最新")))
        assertEquals(Trouble.Failing("b", "有 2 项邮件操作等待提交"), trouble(status("b", "retrying", "有 2 项邮件操作等待提交")))
        assertNull(trouble(status("a", "idle", "已同步至最新"), status("b", "syncing")))
    }

    @Test fun `the word stays while it is tried again`() {
        val last = Trouble.Failing("a", "连接超时")
        assertEquals(last, trouble(status("a", "syncing"), last = last))
        assertEquals(last, trouble(status("a", "writing"), last = last))
        assertNull(trouble(status("a", "idle"), last = last))
        assertNull(trouble(status("a", "syncing"), mailboxes = listOf("b"), last = last))
        assertNull(trouble(status("a", "syncing"), last = Trouble.Offline))
    }
}
