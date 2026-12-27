package app.waftmail.stores

import app.waftmail.core.ComposeRequest
import app.waftmail.core.FolderRole
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Going back always leads to where the user just was, however the window is shaped, and after Android has ended the app. */
class RouterTest {
    private val inbox = Route.Mails(MailList.Inbox)
    private val archive = Route.Mails(MailList(FolderRole.Archive))
    private val sent = Route.Mails(MailList(FolderRole.Sent))
    private val settings = Route.Settings(SettingsPage.Root)
    private val signature = Route.Settings(SettingsPage.Writing)
    private val answer = Composition.Reply("one")

    private fun letter(id: String) = Route.Letter(ThreadRef(id))

    private fun phone() = Router()
    private fun book() = Router().apply { reshape(isSideBySide = true, writesOnPage = true, asksOnPage = true) }
    private fun tablet() = Router().apply { reshape(isSideBySide = true, hasSidebar = true, writesOnPage = true, asksOnPage = true) }

    private val Router.Entry.name: String
        get() = when (this) {
            is Router.Presented -> sheet.toString().substringBefore('(').lowercase()
            is Router.Step -> when (val route = route) {
                is Route.Mails -> route.list.role.name
                is Route.Letter -> route.ref.id
                is Route.Settings -> "Settings${route.page}"
                else -> route.toString().substringBefore('(')
            }
        }
    private val List<Router.Entry>.names get() = joinToString(" ") { it.name }
    private val Router.all get() = stack.names

    /** What is in view: on the left, on the right, and in front of them. */
    private val Router.view get() = listOf(left.lastOrNull(), right.lastOrNull(), front.lastOrNull()).joinToString(" | ") { it?.name ?: "-" }

    /** What is in view after each step back, until there is none any more. */
    private fun Router.wayBack() = buildList {
        while (back() != null) add(view)
    }

    // On one page

    @Test fun aPageOpenedFromASheetLeadsBackToIt() {
        val router = phone().apply {
            push(letter("one"))
            compose(answer)
            push(signature)
        }
        assertEquals("one | - | SettingsWriting", router.view)
        assertTrue(router.isInFront(signature))
        assertFalse(router.isInFront(router.presented[0].id))
        assertEquals(listOf("one | - | compose", "one | - | -", "Inbox | - | -", "- | - | -"), router.wayBack())
    }

    @Test fun aLetterOpenedOneByOneLeadsBackToTheNextOne() {
        val router = phone().apply {
            push(Route.Search("report"))
            present(SheetRoute.Flow)
            push(letter("one"))
        }
        assertEquals(listOf("Search | - | flow", "Search | - | -", "Inbox | - | -", "- | - | -"), router.wayBack())
    }

    @Test fun sheetsAndPagesLieOnEachOtherAsTheyWereOpened() {
        val router = phone().apply {
            compose(answer)
            push(Route.Settings(SettingsPage.Ai))
            present(SheetRoute.ReleaseNotes)
            push(signature)
        }
        assertEquals("compose SettingsAi releasenotes SettingsWriting", router.front.names)
        router.dismiss(SheetRoute.ReleaseNotes)
        assertEquals("What lies on a sheet stays", "compose SettingsAi SettingsWriting", router.front.names)
    }

    @Test fun aNotificationOpensOverWhatIsOpen() {
        val router = phone().apply {
            push(letter("one"))
            compose(answer)
            visit(letter("two"))
            visit(letter("three"))
        }
        assertEquals("Those that nobody answered do not pile up", "Inbox one compose three", router.all)
        router.push(letter("four"))
        router.visit(letter("five"))
        assertEquals("Inbox one compose three four five", router.all)
        assertEquals("one | - | four", router.also { it.back() }.view)
    }

    @Test fun aConversationInViewStaysWhereItIs() {
        val order = listOf("zero", "one", "two")
        val router = phone().apply {
            push(Route.Letter(ThreadRef("one", order = order)))
            reading = "one"
            visit(letter("one"))
        }
        assertEquals("Inbox one", router.all)
        router.visit(Route.Letter(ThreadRef("one", messageId = "m")))
        assertEquals(listOf(inbox, Route.Letter(ThreadRef("one", messageId = "m", order = order))), router.path)
    }

    @Test fun nothingOpensTwice() {
        val router = phone().apply {
            push(letter("one"))
            push(letter("one"))
            go(archive)
            go(archive)
        }
        assertEquals("Inbox one Archive", router.all)
        // With what was between them gone, a list would lie on itself.
        router.apply {
            push(letter("two"))
            go(archive)
            close(letter("two"))
        }
        assertEquals("Inbox one Archive", router.all)
    }

    // On two pages

    @Test fun aPlaceChosenFromTheMailboxesLeadsBackToWhatWasOpen() {
        val router = tablet().apply {
            push(letter("one"), inbox)
            go(archive)
        }
        assertEquals("Nothing of the inbox stands beside another list", "Archive | - | -", router.view)
        assertEquals(archive, router.place)
        assertEquals("The app is only left from where it opened", listOf("Inbox | one | -", "Inbox | - | -"), router.wayBack())
        assertEquals(inbox, router.place)
    }

    @Test fun goingToAndFroBetweenListsLeavesNoTrail() {
        val router = tablet().apply { for (place in listOf(archive, sent, archive, inbox, sent)) go(place) }
        assertEquals("Archive Inbox Sent", router.all)
        router.push(letter("one"), sent)
        router.go(inbox)
        assertEquals("From the one that is left something was opened", "Archive Sent one Inbox", router.all)
    }

    @Test fun anotherLetterTakesThePlaceOfTheOneBesideTheList() {
        val router = book().apply { push(letter("one"), inbox) }
        val page = router.steps.last().id
        router.push(letter("two"), inbox)
        assertEquals("Inbox two", router.all)
        assertEquals("It goes on in the same page", page, router.steps.last().id)
    }

    @Test fun whatWasOpenedLastClosesFirstBesideAMessage() {
        val router = book().apply {
            push(letter("one"), inbox)
            compose(answer)
        }
        assertEquals("The letter is in view beside the answer to it", "one | compose | -", router.view)
        assertTrue(router.isReadingOnLeft)
        router.push(letter("two"))
        assertEquals("two | compose | -", router.view)
        assertEquals(listOf("one | compose | -", "Inbox | one | -", "Inbox | - | -", "- | - | -"), router.wayBack())
    }

    @Test fun aSheetWaitsUntilThePageOpenedFromItIsClosed() {
        val router = book().apply {
            present(SheetRoute.Flow)
            push(letter("one"))
        }
        assertEquals("Inbox | one | -", router.view)
        assertEquals("flow", router.waiting.names)
        assertEquals("Inbox | - | flow", router.also { it.back() }.view)
        assertTrue(router.waiting.isEmpty())
    }

    @Test fun whatTheAiSaidIsThereAgainAfterTheAnswer() {
        val router = book().apply {
            push(letter("one"), inbox)
            present(SheetRoute.Ask("one", null, "words"))
        }
        assertEquals("ask | one | -", router.view)
        router.compose(answer)
        assertEquals("one | compose | -", router.view)
        assertEquals("ask | one | -", router.also { it.back() }.view)
        // Another letter is not what was asked about.
        router.push(letter("two"), inbox)
        assertEquals("Inbox two", router.all)
    }

    @Test fun anAnswerThatWentOutTakesTheQuestionsForItAlong() {
        val router = phone().apply {
            push(letter("one"))
            present(SheetRoute.AiReply("one", null))
            compose(answer)
        }
        assertEquals("one | - | aireply", router.also { it.back() }.view)
        router.compose(answer)
        router.dismiss(router.presented.last().id)
        router.stopAsking("one")
        assertEquals("Inbox one", router.all)
    }

    // When the window changes its shape

    @Test fun whatIsOpenKeepsItsOrderInAnotherShape() {
        val router = phone().apply {
            push(letter("one"))
            present(SheetRoute.Flow)
            push(letter("two"))
        }
        router.reshape(isSideBySide = true, writesOnPage = true)
        assertEquals("Inbox | two | -", router.view)
        router.reshape(isSideBySide = false)
        assertEquals(listOf("one | - | flow", "one | - | -", "Inbox | - | -", "- | - | -"), router.wayBack())
    }

    @Test fun aMessageStaysInViewWhenThereIsOnlyOnePageLeft() {
        val router = book().apply {
            push(letter("one"), inbox)
            compose(answer)
            present(SheetRoute.Own("link") {})
            push(settings)
        }
        router.reshape(isSideBySide = false)
        assertEquals("Inbox one SettingsRoot compose own", router.all)
        router.reshape(isSideBySide = true, writesOnPage = true)
        assertEquals("SettingsRoot | compose | own", router.view)
    }

    // When Android has ended the app

    /** A router that starts from what [this] one has saved. */
    private fun Router.again(written: (String, Composition) -> Composition? = { _, _ -> null }) = Router().also { it.restore(save(written)) }

    @Test fun thePagesKeepTheirPlacesAndIds() {
        val before = tablet().apply {
            push(letter("one"))
            show(listOf(Route.Mails(MailList(FolderRole.Label, "f")), Route.Letter(ThreadRef("two", spam = true, messageId = "m"))))
            go(archive)
        }
        val after = before.again()
        assertEquals(before.stack, after.stack)
        // A page that is opened next is not taken for one that was closed before.
        after.push(Route.Todos)
        assertTrue(after.steps.last().id > before.steps.maxOf { it.id })
        assertEquals(after.steps.size, after.steps.distinctBy { it.id }.size)
    }

    @Test fun aMessageIsBackBelowWhatWasOpenedFromIt() {
        val before = phone().apply {
            push(letter("one"))
            compose(answer)
            present(SheetRoute.Own("contacts:1") {})
            push(signature)
        }
        val page = before.presented[0].id
        val after = before.again { id, asked -> if (id == page && asked == answer) Composition.Draft("draft:1") else null }
        // A sheet of its own cannot be said in words.
        assertEquals("Inbox one compose SettingsWriting", after.all)
        assertEquals(Router.Presented(SheetRoute.Compose(Composition.Draft("draft:1")), page, isBeside = true), after.presented.single())
        after.reshape(isSideBySide = true, writesOnPage = true)
        assertTrue(after.isReadingOnLeft)
        // Without a message to go on with, there are only the pages.
        assertTrue(before.again().presented.isEmpty())
    }

    @Test fun androidIsNotAskedToKeepTooMuch() {
        val all = List(5_000) { "account:thread:$it" }
        val before = phone().apply { for (at in 1..60) push(Route.Letter(ThreadRef(all[at * 50], order = all))) }
        assertEquals("Nobody goes back that far", 24, before.steps.size)
        val long = ComposeRequest("a", emptyList(), emptyList(), emptyList(), "", "x".repeat(200_000), "", attachments = emptyList())
        before.compose(Composition.Restored(long))
        val saved = before.save { _, asked -> asked }
        assertTrue(saved.length < 100_000)
        val after = Router().also { it.restore(saved) }
        assertTrue(after.presented.isEmpty())
        val ref = (after.path.last() as Route.Letter).ref
        assertEquals(all[3_000], ref.id)
        assertEquals(listOf(all[2_999], all[3_001]), ref.order.indexOf(ref.id).let { listOf(ref.order[it - 1], ref.order[it + 1]) })
    }

    @Test fun whatCannotBeReadIsPassedOver() {
        val router = Router().apply { restore("[{\"id\":1}]") }
        assertEquals(listOf<Route>(inbox), router.path)
        assertNull(router.writing)
        assertTrue(router.presented.isEmpty())
    }
}
