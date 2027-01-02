import QtQuick
import QtTest

import Logos.Theme

import "../qml"
import "../qml/HurdlingCats"
import "../qml/HurdlingCats/logic.js" as Logic

TestCase {
    id: test
    name: "Views"
    when: windowShown
    width: 1100
    height: 720
    visible: true

    property var bridge
    property var app

    Component { id: bridges; FakeBridge {} }
    Component { id: apps; Main {} }

    function init() {
        bridge = createTemporaryObject(bridges, test)
        bridge.adapterList = [bridge.adapter("one")]
        bridge.chatList = [bridge.chat("one", "x"), bridge.chat("one", "y")]
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        app.store.listPause = 0
        waitForRendering(app)
    }

    // A dialog that is still open when its app goes keeps the keyboard from the next test.
    function cleanup() {
        bridge.hold = false
        bridge.release()
        for (let i = 0; i < 3 && app.dialogOpen; ++i) {
            keyClick(Qt.Key_Escape)
            wait(0)
        }
        tryCompare(app, "dialogOpen", false)
    }

    // Every item below `item` with the objectName, as they are.
    function all(name, item, found) {
        found = found || []
        item = item || app
        if (item.objectName === name)
            found.push(item)
        for (const child of item.children || [])
            all(name, child, found)
        return found
    }

    // Menus and dialogs are not among the items.
    function child(name) {
        return findChild(app, name)
    }

    function one(name, item) {
        const found = all(name, item)
        verify(found.length > 0, name)
        return found[0]
    }

    // What the list shows, from the top.
    function titles() {
        return all("rowTitle").sort((a, b) => a.mapToItem(app, 0, 0).y - b.mapToItem(app, 0, 0).y).map(t => t.text)
    }

    function shows(expected) {
        tryVerify(() => JSON.stringify(titles()) === JSON.stringify(expected), 1000, titles() + " but not " + expected)
    }

    function open(i) {
        app.store.open(bridge.chatList[i].place)
        waitForRendering(app)
    }

    function test_network_text_is_shown_as_typed() {
        const hostile = "<img src='https://evil.example/x'><a href='https://evil.example'>bank.example</a>"
        const m = bridge.message("m1", hostile, false)
        m.body.value.html = hostile
        bridge.history = { x: [m] }
        open(0)
        const text = one("text")
        compare(text.textFormat, TextEdit.PlainText)
        compare(text.text, hostile)
        verify(one("security").text.indexOf("Sealed with wax") >= 0)
    }

    function test_only_what_can_be_done_is_offered() {
        const m = bridge.message("m1", "hi", false)
        m.can = ["reply"]
        bridge.history = { x: [m] }
        open(0)
        const row = one("message:m1")
        mouseMove(row, row.width / 2, row.height / 2)
        tryVerify(() => all("reply", row).length === 1)
        for (const name of ["react", "thread"])
            verify(!all(name, row)[0].visible, name)
        mouseClick(row, 60, row.height - 8, Qt.RightButton)
        const menu = findChild(row.menus, "messageMenu")
        tryVerify(() => menu.opened)
        const offered = []
        for (let i = 0; i < menu.count; ++i)
            if (menu.itemAt(i).visible)
                offered.push(menu.itemAt(i).text)
        compare(offered, ["Reply", "Copy text", "Message info"])
    }

    function test_every_kind_of_body_says_something() {
        const bodies = [{ type: "media", value: { kind: "video", name: "cat.mp4", caption: "jumps", image: null } },
                        { type: "media", value: { kind: "image", name: "3 of 5 parts arrived", caption: null, image: null } },
                        { type: "media", value: { kind: "file", name: "6 of 8 parts arrived", caption: null, image: null, file: null } },
                        { type: "deleted" }, { type: "locked" }, { type: "unsupported", value: "a poll" }]
        bridge.history = { x: bodies.map((b, i) => Object.assign(bridge.message("m" + i, "", false), { body: b })) }
        open(0)
        const notes = () => all("bodyNote").filter(t => t.visible).map(t => t.text)
        tryVerify(() => notes().length === 6)
        for (const word of ["cat.mp4", "Picture not shown: 3 of 5", "File not shown: 6 of 8", "deleted", "can't read", "a poll"])
            verify(notes().some(n => n.indexOf(word) >= 0), word)
        verify(all("text").some(t => t.visible && t.text === "jumps"))
    }

    // --- pictures ---

    // Stands in for what Basecamp does with a data URL.
    property var host: ({ sourceFor: url => url, release: () => {} })
    function inChat() { return all("picture", one("messageList")) }

    function test_a_picture_has_its_place_before_it_is_there() {
        app.store.pictures.host = host
        bridge.history = { x: [bridge.picture("p1", 720, 1120, "my cat"), bridge.picture("p2", 48, 32)] }
        bridge.hold = true
        open(0)
        tryVerify(() => { bridge.release(); return inChat().length === 2 })
        const shown = key => all("picture", one("message:" + key))[0]
        compare([shown("p1").width, shown("p1").height], [180, 280])
        compare([shown("p2").width, shown("p2").height], [48, 32])
        compare(all("text", one("message:p1"))[0].text, "my cat")
        tryVerify(() => { bridge.release(); return shown("p1").ready && shown("p2").ready })
        compare([shown("p1").width, shown("p1").height], [180, 280])
    }

    function test_a_picture_opens_large_and_closes() {
        app.store.pictures.host = host
        bridge.history = { x: [bridge.picture("p1", 480, 320, "my cat")] }
        open(0)
        tryVerify(() => inChat().length === 1 && inChat()[0].ready)
        mouseClick(inChat()[0])
        const view = child("pictureView")
        tryVerify(() => view.opened)
        verify(app.dialogOpen)
        compare(bridge.called("image").length, 1, "the one it has")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !view.visible)
        one("messageList").forceActiveFocus()
        keyClick(Qt.Key_Return)
        tryVerify(() => view.opened)
        mouseClick(findChild(view.contentItem, "closePicture"))
        tryVerify(() => !view.visible)
        compare(app.store.viewing, null)
    }

    function test_a_picture_that_failed_can_be_asked_for_again() {
        app.store.pictures.host = host
        bridge.history = { x: [bridge.picture("p1", 480, 320)] }
        bridge.failures = { image: "failed" }
        open(0)
        tryVerify(() => all("pictureAgain", one("messageList")).some(l => l.visible))
        mouseClick(inChat()[0])
        compare(app.store.viewing, null, "nothing to show large")
        bridge.failures = {}
        mouseClick(all("pictureAgain", one("messageList"))[0])
        tryVerify(() => inChat()[0].ready)
    }

    function test_a_picked_picture_is_sent_with_words_or_without() {
        app.store.pictures.host = host
        open(0)
        const composer = one("composer")
        verify(!composer.sendable)
        composer.attach("/home/me/my cat.png")
        compare(bridge.called("open_image")[0].args, ["/home/me/my cat.png"])
        tryVerify(() => one("attached").visible && all("picture", one("attached"))[0].ready)
        open(1)
        verify(!one("attached").visible)
        open(0)
        verify(one("attached").visible, "a draft keeps it")
        mouseClick(one("sendButton"))
        compare([sends()[0].text, sends()[0].image.data], ["", bridge.cat])
        verify(!one("attached").visible && !composer.sendable)
        open(1)
        open(0)
        verify(!one("attached").visible, "what was sent is no draft")
        compare(app.store.drafts.size, 0)
        composer.attach("/home/me/my cat.png")
        one("messageField").text = "my cat"
        keyClick(Qt.Key_Return)
        compare([sends()[1].text, sends()[1].image.name], ["my cat", "cat.png"])
        tryVerify(() => inChat().length === 2)
        composer.attach("/home/me/my cat.png")
        waitForRendering(app)
        mouseClick(one("detach"))
        one("messageField").text = "no cat"
        keyClick(Qt.Key_Return)
        compare(sends()[2].image, null)
    }

    function test_nothing_is_sent_while_the_file_is_read() {
        open(0)
        const composer = one("composer")
        bridge.hold = true
        composer.attach("/home/me/cat.png")
        one("messageField").text = "look"
        verify(one("attachedName").text.indexOf("Reading cat.png") >= 0)
        composer.submit()
        compare(sends().length, 0)
        bridge.failures = { open_image: "not_possible" }
        bridge.release()
        verify(!one("attached").visible)
        compare(one("messageField").text, "look")
        verify(child("toast").visible || one("toast").visible)
    }

    function test_a_picture_that_was_not_sent_stays_in_sight() {
        app.store.pictures.host = host
        open(0)
        one("composer").attach("/home/me/cat.png")
        bridge.failures = { act: "failed" }
        one("composer").submit()
        tryVerify(() => all("sendAgain").some(l => l.visible))
        tryVerify(() => all("picture", one("pending"))[0].ready)
        bridge.failures = {}
        mouseClick(one("sendAgain"))
        compare(sends()[1].image.data, bridge.cat)
    }

    function test_a_picture_that_was_not_kept_says_so() {
        app.store.setDraft(JSON.stringify(Object.values(bridge.chatList[0].place)), { text: "my cat", replyTo: null, lost: "cat.png" })
        open(0)
        verify(one("attached").visible)
        compare(one("attachedName").text, "cat.png wasn't kept. Attach it again to send it.")
        one("composer").attach("/home/me/cat.png")
        compare([one("attachedName").text, one("messageField").text], ["cat.png", "my cat"])
        mouseClick(one("detach"))
        verify(!one("attached").visible)
        const place = bridge.chatList[0].place
        app.store.outbox = { [JSON.stringify(Object.values(place))]: [
            { request: "r", place: place, text: "", replyTo: null, chat: app.store.selectedKey, parent: null, lost: "cat.png",
              state: "failed", note: "Not sent: no", attempts: 0, due: 0, key: null, run: null }] }
        tryVerify(() => all("pendingState").some(t => t.text.indexOf("Not sent: no. cat.png wasn't kept.") === 0))
        verify(!one("sendAgain").visible && one("discard").visible)
    }

    function test_an_account_that_sends_no_pictures_offers_none() {
        open(0)
        verify(one("attachButton").visible)
        const other = bridge.adapter("one")
        other.accounts[0].sends_images = false
        other.accounts[0].max_file = 0
        bridge.adapterList = [other]
        app.store.refreshAdapters()
        tryVerify(() => !one("attachButton").visible)
    }

    function test_no_picture_is_offered_to_an_app_that_shows_only_text() {
        bridge.chatList[0].conversation.text_only = true
        app.store.refreshConversations()
        open(1)
        verify(one("attachButton").visible)
        open(0)
        tryVerify(() => !one("attachButton").visible)
        verify(!one("recordButton").visible)
    }

    // --- files and voice messages ---

    function voice() { return Object.assign(bridge.file("v1", "Voice message.ogg", 9000, 7200), {}) }

    function test_a_picked_file_is_sent_and_a_received_one_is_saved() {
        bridge.history = { x: [bridge.file("f1", "../notes/trip.pdf", 2100, null, "our trip")] }
        open(0)
        tryVerify(() => all("fileName", one("messageList")).length === 1)
        const row = one("message:f1")
        compare(all("fileAbout", row)[0].text, "3 KB")
        compare(all("text", row)[0].text, "our trip")
        verify(!all("playButton", row)[0].visible)
        mouseClick(all("saveFile", row)[0])
        const [place, key, folder, name] = bridge.called("save_file")[0].args
        compare([JSON.parse(place), key, name], [bridge.chatList[0].place, "f1", "../notes/trip.pdf"])
        verify(folder.startsWith("/"), "a path, and no URL: " + folder)
        tryVerify(() => one("toast").visible)

        one("composer").attach("/home/me/trip.pdf")
        compare(bridge.called("open_file")[0].args, ["/home/me/trip.pdf", 40960])
        tryVerify(() => all("fileName", one("attached")).length === 1)
        verify(!one("recordButton").visible)
        mouseClick(one("sendButton"))
        compare([sends()[0].type, sends()[0].file], ["send_file", bridge.pickedFile])
        tryVerify(() => all("fileName", one("messageList")).length === 2)
        verify(!one("attached").visible)
    }

    function test_a_voice_message_is_recorded_and_sent() {
        open(0)
        mouseClick(one("recordButton"))
        verify(one("recorder").visible && !one("messageField").visible)
        compare(bridge.called("record")[0].args, [40960])
        bridge.recording = { ms: 7200, most_ms: 52000, level: 36, full: false }
        tryCompare(one("recordedTime"), "text", "Recording 0:07 of 0:52")
        mouseClick(one("sendRecording"))
        compare([sends()[0].type, sends()[0].text, sends()[0].file], ["send_file", "", bridge.said])
        verify(!one("recorder").visible && one("messageField").activeFocus)
        tryVerify(() => all("playButton", one("messageList")).length === 1)
    }

    function test_a_recording_can_be_listened_to_first_or_thrown_away() {
        open(0)
        one("messageField").text = "hear this"
        mouseClick(one("recordButton"))
        mouseClick(one("stopRecording"))
        compare(sends().length, 0)
        tryVerify(() => all("playButton", one("attached")).length === 1)
        waitForRendering(app)
        mouseClick(all("playButton", one("attached"))[0])
        compare(bridge.called("play_file")[0].args, [bridge.said.data])
        mouseClick(one("sendButton"))
        compare([sends()[0].text, sends()[0].file], ["hear this", bridge.said])
        tryVerify(() => bridge.called("stop_playing").length === 1, 5000, "its button is gone")

        mouseClick(one("recordButton"))
        keyClick(Qt.Key_Escape)
        verify(!one("recorder").visible)
        compare(bridge.called("discard_recording").length, 1)
        mouseClick(one("recordButton"))
        open(1)
        compare(bridge.called("discard_recording").length, 2)
        verify(!one("recorder").visible)
        compare(sends().length, 1)
    }

    function test_a_full_recording_waits_to_be_sent() {
        open(0)
        mouseClick(one("recordButton"))
        bridge.recording = { ms: 52000, most_ms: 52000, level: 0, full: true }
        tryVerify(() => one("attached").visible)
        compare(bridge.called("recorded").length, 1)
        compare(sends().length, 0)
    }

    function test_without_a_microphone_it_says_so() {
        open(0)
        bridge.failures = { record: "not_possible" }
        mouseClick(one("recordButton"))
        verify(!one("recorder").visible)
        verify(one("toast").visible)
    }

    function test_one_voice_message_plays_at_a_time() {
        bridge.history = { x: [voice(), Object.assign(voice(), { key: "v2" })] }
        open(0)
        const button = key => all("playButton", one("message:" + key))[0]
        const about = key => all("fileAbout", one("message:" + key))[0].text
        tryVerify(() => all("playButton", one("messageList")).length === 2)
        compare(about("v1"), "0:07")
        waitForRendering(app)
        mouseClick(button("v1"))
        compare(bridge.called("play")[0].args, [JSON.stringify(bridge.chatList[0].place), "v1"])
        bridge.playing = { ms: 3000, of_ms: 7200 }
        tryVerify(() => about("v1") === "0:03 of 0:07")
        mouseClick(button("v2"))
        compare([about("v1"), bridge.called("play")[1].args[1]], ["0:07", "v2"])
        tryVerify(() => about("v2").indexOf(" of ") > 0)
        bridge.playing = null
        tryVerify(() => app.store.sounds.playing === "")
        one("messageList").forceActiveFocus()
        keyClick(Qt.Key_Return)
        compare(bridge.called("play").length, 3)
        keyClick(Qt.Key_Return)
        compare(app.store.sounds.playing, "")
    }

    function test_each_chat_keeps_its_draft() {
        const field = () => one("messageField")
        open(0)
        field().text = "for x"
        open(1)
        compare(field().text, "")
        field().text = "for y"
        open(0)
        compare(field().text, "for x")
        field().forceActiveFocus()
        keyClick(Qt.Key_Return)
        compare(field().text, "")
        compare(JSON.parse(bridge.called("act")[0].args[1]).text, "for x")
        open(1)
        compare(field().text, "for y")
    }

    // As after a restart, while the keyring keeps the hub waiting.
    function keptLater(text) {
        const k = JSON.stringify(["one", "a", "x"])
        bridge.kept = JSON.stringify({ drafts: { [k]: { text: text, replyTo: null, chat: k } }, outbox: [] })
        bridge.failures = { kept: "unavailable" }
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        app.store.retryDelay = 20
        waitForRendering(app)
        open(0)
    }

    function test_a_kept_draft_is_in_the_field() {
        keptLater("from before")
        compare(one("messageField").text, "")
        bridge.failures = {}
        tryCompare(one("messageField"), "text", "from before", 4000)
    }

    function test_a_kept_draft_does_not_replace_what_is_being_typed() {
        keptLater("from before")
        one("messageField").text = "typed since"
        bridge.failures = {}
        tryCompare(app.store, "keptIn", "keyring", 4000)
        compare(one("messageField").text, "typed since")
    }

    function test_settings_say_how_drafts_are_kept_data() {
        return [{ tag: "keyring", keyIn: "keyring", failures: {}, says: /^Kept .* encrypted$/ },
                { tag: "file", keyIn: "file", failures: {}, says: /^Kept .* without real encryption/ },
                { tag: "opening", failures: { kept: "unavailable" }, says: /^Not kept yet/ },
                { tag: "locked", failures: { kept: "failed" }, says: /^Lost when you quit: no$/ }]
    }

    function test_settings_say_how_drafts_are_kept(data) {
        bridge.keyIn = data.keyIn || ""
        bridge.failures = data.failures
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        app.openSettings(1)
        tryVerify(() => one("keptRow").visible)
        verify(data.says.test(one("keptRow").subtitle), one("keptRow").subtitle)
    }

    function test_a_stopped_adapter_leaves_the_open_chat_named() {
        open(0)
        const security = one("security").text
        bridge.adapterList = [bridge.adapter("one", "not_running")]
        bridge.chatList = []
        bridge.event("adapters_changed")
        tryVerify(() => one("stoppedNotice").visible)
        compare(one("chatTitle").text, "Chat x")
        compare(one("security").text, security)
    }

    function test_search_filters_the_list() {
        one("search").text = "chat y"
        waitForRendering(app)
        shows(["Chats", "Chat y", "Messages"])
    }

    // --- searching messages ---

    // Types it, and waits until the search is done.
    function search(text) {
        app.store.search.delay = 0
        one("search").text = text
        tryCompare(app.store.search, "phase", "done")
        waitForRendering(app)
    }

    function lines() {
        return all("rowLine").sort((a, b) => a.mapToItem(app, 0, 0).y - b.mapToItem(app, 0, 0).y).map(t => t.text)
    }

    function test_a_found_message_says_where_and_by_whom() {
        const hostile = "<img src='https://evil.example/x'> the cat sat"
        bridge.history = { x: [bridge.message("m1", "A Cat", true)], y: [bridge.message("m2", hostile, false)] }
        bridge.peopleList = [{ module: "one", address: "@them", name: "Zoe <b>" }]
        bridge.event("conversations_changed")
        search("cat")
        shows(["Messages", "Chat x", "Chat y"])
        compare(lines(), ["You: A <b>Cat</b>", "Zoe &lt;b&gt;: …the <b>cat</b> sat"])
        compare(one("searchNote").text, "Searched the newest 500 messages of 2 chats")
        // The picture in it, which starts earlier, is text too.
        search("evil")
        compare(lines(), ["Zoe &lt;b&gt;: …src='https://<b>evil</b>.example/x'&gt; the cat sat"])
    }

    function test_no_match_is_said_only_once_it_is_known() {
        bridge.fill("x", 3)
        one("search").text = "zebra"
        waitForRendering(app)
        verify(!one("emptyList").visible)
        compare(one("searchNote").text, "Searching…")
        search("zebras")
        tryVerify(() => one("emptyList").visible)
        compare(one("emptyList").title, "No match for zebras")
        compare(one("emptyList").message, "Searched the newest 500 messages of 2 chats")
        // With a chat of that name there is a list, which says it at its end.
        search("chat")
        compare(one("searchNote").text, "No match in the newest 500 messages of 2 chats")
    }

    function test_a_found_message_opens_in_its_chat() {
        bridge.fill("x", 450)
        bridge.fill("y", 3)
        search("text 77")
        shows(["Messages", "Chat x", "Chat x", "Chat x", "1 more in Chat x"])
        mouseClick(all("moreFound:" + JSON.stringify(["one", "a", "x"]))[0])
        waitForRendering(app)
        mouseClick(all("hit:" + JSON.stringify(["one", "a", "x"]) + "x77")[0])
        const list = one("messageList")
        const top = () => all("message:x77")[0].mapToItem(list, 0, 0).y
        tryVerify(() => all("message:x77").length === 1 && Math.abs(top() - list.height / 4) < 3)
        compare(app.store.main.marked, "x77")
        tryCompare(app.store.main, "marked", "", 3000)
        verify(Math.abs(top() - list.height / 4) < 3, "it stays there")
        // The next one is a click away.
        compare(one("search").text, "text 77")
        verify(!one("farNew").visible)
    }

    function test_more_found_in_a_chat_are_shown_by_keyboard_in_a_narrow_window() {
        app.width = 420
        bridge.fill("x", 20)
        keyClick(Qt.Key_F, Qt.ControlModifier)
        search("text 1")
        shows(["Messages", "Chat x", "Chat x", "Chat x", "8 more in Chat x"])
        compare(lines(), ["@them: <b>text</b> <b>1</b>9", "@them: <b>text</b> <b>1</b>8", "@them: <b>text</b> <b>1</b>7"])
        const list = one("chatList")
        keyClick(Qt.Key_Down)
        tryVerify(() => list.activeFocus)
        for (let i = 0; i < 3; ++i)
            keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        tryVerify(() => list.count === 14)
        // Past the last one is only what the search says of itself.
        for (let i = 0; i < 20; ++i)
            keyClick(Qt.Key_Down)
        compare(list.currentIndex, 12)
        keyClick(Qt.Key_Return)
        tryVerify(() => one("messageList").visible)
        compare(app.store.main.marked, "x1")
        // Another search starts with few again.
        search("text")
        compare(list.count, 6)
    }

    function test_enter_opens_a_found_message_before_it_starts_a_chat() {
        bridge.history = { x: [bridge.message("m1", "my umbrella", false)] }
        keyClick(Qt.Key_F, Qt.ControlModifier)
        search("umbrella")
        shows(["Messages", "Chat x", "Start a chat with umbrella…"])
        keyClick(Qt.Key_Return)
        compare(app.store.selected.conversation, "x")
        verify(!app.dialogOpen)
    }

    function test_a_narrow_window_shows_one_pane() {
        app.width = 420
        waitForRendering(app)
        verify(one("chatList").visible)
        verify(!one("messageList").visible)
        open(0)
        verify(!one("chatList").visible)
        verify(one("messageList").visible)
        mouseClick(one("header").backButtonItem)
        compare(app.store.selected, null)
    }

    function test_an_opened_chat_shows_its_newest_message() {
        bridge.fill("x", 130)
        bridge.history.x[129].body.value.plain = "line\n".repeat(8)
        open(0)
        const list = one("messageList")
        tryVerify(() => list.atYEnd)
        bridge.history.x.push(bridge.message("new", "another\n".repeat(6), false))
        bridge.event("changed", bridge.chatList[0].place)
        tryVerify(() => list.atYEnd && all("message:new").length === 1)
        compare(app.store.main.messages.length, 51)
    }

    function test_an_empty_chat_opened_after_a_long_one_says_so() {
        bridge.fill("x", 50)
        open(0)
        tryVerify(() => one("messageList").count === 50)
        open(1)
        tryVerify(() => one("noMessages").visible)
        compare(one("noMessages").text, "No messages yet")
    }

    function test_scrolling_up_loads_older_messages() {
        bridge.fill("x", 130)
        open(0)
        compare(app.store.main.messages.length, 50)
        const list = one("messageList")
        verify(one("messageList").stick)
        tryVerify(() => {
            mouseWheel(list, list.width / 2, list.height / 2, 0, 1200)
            return app.store.main.messages.length === 130
        }, 10000)
        verify(!one("messageList").stick)
        verify(one("olderText").text.indexOf("Start") >= 0)
    }

    // --- reading ---

    function test_a_chat_with_news_opens_where_it_starts() {
        bridge.fill("x", 120)
        bridge.readTo = { x: "x69" }
        bridge.chatList[0].conversation.unread = 50
        bridge.event("conversations_changed")
        open(0)
        const list = one("messageList")
        const top = () => all("message:x70")[0].mapToItem(list, 0, 0).y
        tryVerify(() => all("message:x70").length === 1 && Math.abs(top() - list.height / 4) < 3)
        verify(all("newLine", one("message:x70"))[0].visible)
        verify(one("jumpButton").visible)
        tryVerify(() => /^\d+ new$/.test(one("newBelow").text))
        // And it rests there: it once went back and forth to the same place for ever, which kept
        // the processor busy.
        wait(300)
        let moves = 0
        const count = () => ++moves
        list.contentYChanged.connect(count)
        wait(300)
        list.contentYChanged.disconnect(count)
        compare(moves, 0)
        // Nothing moves when more arrives.
        const before = top()
        bridge.history.x.push(bridge.message("late", "late\nlate\nlate", false))
        bridge.event("changed", bridge.chatList[0].place)
        wait(100)
        verify(Math.abs(top() - before) < 1, "moved")
        mouseClick(one("jumpButton"))
        tryVerify(() => list.atYEnd && list.stick)
        verify(!one("jumpButton").visible)
        tryCompare(app.store.main, "newestSeen", "late")
    }

    function test_news_that_fit_open_at_the_bottom() {
        bridge.fill("x", 120)
        bridge.readTo = { x: "x116" }
        bridge.chatList[0].conversation.unread = 3
        bridge.event("conversations_changed")
        open(0)
        tryVerify(() => one("messageList").atYEnd)
        wait(50)
        verify(one("messageList").stick)
        verify(all("newLine", one("message:x117"))[0].visible)
    }

    function test_few_messages_with_news_are_at_the_bottom_data() {
        return [{ tag: "tall", height: 900 }, { tag: "low", height: 420 }]
    }

    function test_few_messages_with_news_are_at_the_bottom(data) {
        app.height = data.height
        bridge.fill("x", 9)
        bridge.readTo = { x: "x4" }
        bridge.chatList[0].conversation.unread = 4
        bridge.event("conversations_changed")
        open(0)
        const list = one("messageList")
        wait(300)
        for (const w of [1500, 900, 1300]) {
            app.width = w
            wait(100)
            verify(list.stick && list.atYEnd)
            verify(!one("jumpButton").visible)
        }
    }

    function test_sending_goes_to_the_bottom() {
        bridge.fill("x", 120)
        open(0)
        const list = one("messageList")
        tryVerify(() => list.atYEnd)
        mouseWheel(list, list.width / 2, list.height / 2, 0, 1200)
        tryVerify(() => !list.stick)
        one("messageField").text = "hi"
        mouseClick(one("sendButton"))
        tryVerify(() => list.atYEnd && list.stick)
        compare(app.store.main.messages[app.store.main.messages.length - 1].body.value.plain, "hi")
    }

    // --- what a chat's state offers ---

    function become(type, value, more) {
        Object.assign(bridge.chatList[0].conversation, { state: { type: type, value: value } }, more)
        bridge.event("conversations_changed")
        open(0)
    }

    function test_states_data() {
        return [{ tag: "invited", says: "You're invited to this chat.", offers: ["decline", "accept"] },
                { tag: "joinable", says: "You haven't joined this channel.", offers: ["accept"] },
                { tag: "read_only", says: "You can only read this chat: closed", offers: [] },
                { tag: "ended", says: "closed", offers: ["continueChat"] }]
    }

    function test_states(data) {
        become(data.tag, "closed", { peer: "@bob" })
        verify(!one("composer").visible)
        compare(one("insteadText").text, data.says)
        compare(["decline", "accept", "continueChat"].filter(n => one(n).visible), data.offers)
    }

    function test_an_ended_chat_leads_to_a_new_one_and_back() {
        become("ended", "over", { peer: "@bob" })
        mouseClick(one("continueChat"))
        const live = bridge.chat("one", "with @bob")
        live.conversation.peer = "@bob"
        bridge.chatList = bridge.chatList.concat([live])
        bridge.event("conversations_changed")
        compare(app.store.selected.conversation, "with @bob")
        tryVerify(() => one("messageField").activeFocus)
        tryVerify(() => all("openEarlier").some(l => l.visible))
        mouseClick(all("openEarlier").find(l => l.visible))
        compare(app.store.selected.conversation, "x")
        tryVerify(() => titles().indexOf("Earlier chats (1)") >= 0)
    }

    // --- spaces ---

    function spaces() {
        const channel = (id, more) => {
            const c = bridge.chat("one", id)
            Object.assign(c.conversation, { kind: "channel", name: id }, more)
            return c
        }
        bridge.chatList = bridge.chatList.concat([channel("general"), channel("nix"), channel("lobby", { state: { type: "joinable" } })])
        bridge.spaceList = [bridge.space("one", "cats", { "": ["general"], Eng: ["nix", "lobby"] })]
        bridge.event("conversations_changed")
    }

    function click(title) {
        const row = all("rowTitle").find(t => t.text === title)
        verify(row, title)
        mouseClick(row, 5, 5)
        waitForRendering(app)
    }

    function test_a_channel_is_found_and_joined_in_its_space() {
        spaces()
        shows(["Chat x", "Chat y"])
        mouseClick(one("spacesTab"))
        shows(["Space cats"])
        click("Space cats")
        shows(["Space cats", "general", "Eng", "nix", "1 more to join"])
        click("Eng")
        shows(["Space cats", "general", "Eng", "1 more to join"])
        click("1 more to join")
        click("lobby")
        mouseClick(one("accept"))
        compare(JSON.parse(bridge.called("accept_invite")[0].args[0]).conversation, "lobby")
        mouseClick(one("chatsTab"))
        shows(["Chat x", "Chat y"])
    }

    function test_a_space_found_by_search_opens_in_its_tab() {
        spaces()
        one("search").text = "space c"
        shows(["Channels", "general", "nix", "lobby", "Spaces", "Space cats", "Messages"])
        click("Space cats")
        compare(one("search").text, "")
        compare(app.store.ui.tab, "spaces")
        tryVerify(() => titles().indexOf("general") >= 0)
    }

    // --- threads ---

    function threaded() {
        const m = bridge.message("q", "who feeds them?", false)
        m.can = ["thread", "reply"]
        m.thread = { conversation: "t", count: 2, unread: 1, activity_ms: Date.now() }
        bridge.history = { x: [m, bridge.message("q2", "anyone", false)], t: [bridge.message("t1", "me", false)] }
        bridge.threadLists = { x: [m] }
        bridge.chatList[0].conversation.unread_threads = 1
        bridge.event("conversations_changed")
        open(0)
    }

    function test_a_thread_opens_beside_its_chat() {
        threaded()
        verify(one("threadsLine").visible)
        tryVerify(() => all("threadLine").some(l => l.visible))
        mouseClick(all("threadLine").find(l => l.visible))
        tryVerify(() => one("side").panelOpen)
        verify(all("message:t1").length === 1)
        const field = all("messageField", one("threadComposer"))[0]
        tryVerify(() => field.activeFocus)
        field.text = "I can"
        keyClick(Qt.Key_Return)
        const sent = bridge.called("act").filter(c => JSON.parse(c.args[1]).type === "send")
        compare(JSON.parse(sent[0].args[0]).conversation, "t")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !one("side").panelOpen)
        compare(app.store.panel, "")
        verify(app.store.selected)
        tryVerify(() => all("messageField", one("composer"))[0].activeFocus)
    }

    function test_threads_with_news_are_listed() {
        threaded()
        app.store.showPanel("threads")
        tryVerify(() => all("threadEntry").length === 1)
        mouseClick(one("threadEntry"))
        compare(app.store.thread.place.conversation, "t")
    }

    // --- looks ---

    function test_colours_can_be_read() {
        const light = c => [c.r, c.g, c.b].map(v => v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4))
                                          .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0)
        const contrast = (a, b) => (Math.max(light(a), light(b)) + 0.05) / (Math.min(light(a), light(b)) + 0.05)
        const grounds = [Theme.palette.background, Theme.palette.backgroundSecondary, Theme.palette.surface]
        compare(contrast(Theme.colors.white, Theme.colors.black), 21)
        compare(Tints.all.length, 8)
        for (let i = -1; i < 8; ++i) {
            // Your own name is only ever on the first.
            for (const ground of i < 0 ? grounds.slice(0, 1) : grounds)
                verify(contrast(Tints.of(i), ground) >= 4.5, i + " on " + ground)
            const fill = Tints.fill(i)
            compare(fill.a, 1, "the same on every ground")
            verify(contrast(Tints.of(i), fill) >= 4.5, "letter " + i)
        }
    }

    function talk() {
        const bob = bridge.message("m1", "hi", false)
        const more = Object.assign(bridge.message("m2", "", false), { body: { type: "deleted" } })
        const mine = Object.assign(bridge.message("m3", "yes", true), { sent: { type: "delivered" } })
        bridge.history = { x: [bob, more, mine] }
        bridge.chatList[0].conversation.peer = "@them"
        bridge.memberList = [{ address: "@them", name: "Robert", me: false }]
        bridge.event("conversations_changed")
        open(0)
    }

    function test_a_person_has_one_colour_in_every_place() {
        talk()
        app.store.showPanel("details")
        tryVerify(() => all("member").length === 1)
        const shown = all("senderAvatar", one("message:m1"))[0]
        const face = shown.color
        compare(all("sender", one("message:m1"))[0].color, Tints.of(shown.face.tint))
        compare(one("headerAvatar").color, face)
        compare(one("memberAvatar").color, face)
        compare(all("rowAvatar", child("chatList").itemAtIndex(0))[0].color, face)
        verify(!Qt.colorEqual(all("senderAvatar", one("message:m3"))[0].color, face))
    }

    function test_messages_line_up_beside_the_avatars() {
        talk()
        const left = name => all(name).filter(t => t.visible).map(t => Math.round(t.mapToItem(one("messageList"), 0, 0).x))
        const margin = one("composer").x
        compare(all("senderAvatar").length, 2)
        compare(left("senderAvatar"), [margin, margin])
        const at = left("text")[0]
        verify(at >= margin + 28)
        for (const x of left("text").concat(left("sender"), left("bodyIcon"), left("sentIcon")))
            compare(x, at)
        const day = one("dayLine")
        verify(Math.abs(day.mapToItem(app, day.width / 2, 0).x
                        - one("messageList").mapToItem(app, one("messageList").width / 2, 0).x) <= 1)
        app.width = 640
        tryVerify(() => one("messageList").width < 420)
        tryVerify(() => all("senderAvatar").length === 0)
        tryVerify(() => left("text").concat(left("sender"), left("bodyIcon")).every(x => x === one("composer").x))
    }

    function test_the_open_chat_is_marked_in_the_list() {
        open(1)
        const marked = () => all("openBar").filter(b => b.visible).map(b => b.parent.row.title)
        tryVerify(() => JSON.stringify(marked()) === '["Chat y"]')
    }

    // --- widths ---

    function test_what_shows_at_each_width_data() {
        return [{ tag: "1500", list: 320, chat: true, panel: 320 }, { tag: "1000", list: 320, chat: true, panel: 320 },
                { tag: "880", list: 320, chat: false, panel: 560 }, { tag: "700", list: 260, chat: false, panel: 440 },
                { tag: "599", list: 0, chat: false, panel: 599 }, { tag: "280", list: 0, chat: false, panel: 280 }]
    }

    function test_what_shows_at_each_width(data) {
        app.width = Number(data.tag)
        open(0)
        const list = one("chatList"), side = one("side")
        compare(list.visible ? Math.round(list.width) : 0, data.list)
        app.store.showPanel("details")
        waitForRendering(app)
        compare(all("composer")[0].visible, data.chat)
        compare(side.panelFrameItem.width, data.panel)
        app.store.closePanel()
        verify(all("composer")[0].visible)
        // Nothing sticks out of the header, however narrow.
        const header = one("header")
        for (const name of ["chatTitle", "security", "moreButton"]) {
            const item = all(name)[0]
            verify(item.mapToItem(header, item.width, 0).x <= header.width, name)
        }
    }

    // --- keyboard ---

    function test_the_keyboard_alone_finds_opens_and_answers() {
        spaces()
        keyClick(Qt.Key_F, Qt.ControlModifier)
        tryVerify(() => one("search").textInput.activeFocus)
        for (const c of "chat y")
            keyClick(c)
        keyClick(Qt.Key_Return)
        compare(app.store.selected.conversation, "y")
        tryVerify(() => one("messageField").activeFocus)
        keyClick("h")
        keyClick("i")
        keyClick(Qt.Key_Return, Qt.ShiftModifier)
        compare(sends().length, 0)
        keyClick(Qt.Key_Return)
        compare(sends()[0].text, "hi")
        keyClick(Qt.Key_Escape)
        compare(one("search").text, "")
        keyClick(Qt.Key_Up, Qt.AltModifier)
        compare(app.store.selected.conversation, "x")
        keyClick(Qt.Key_I, Qt.ControlModifier)
        compare(app.store.panel, "details")
        keyClick(Qt.Key_2, Qt.ControlModifier)
        shows(["Space cats"])
        keyClick(Qt.Key_Comma, Qt.ControlModifier)
        verify(app.showSettings)
        keyClick(Qt.Key_Escape)
        verify(!app.showSettings)
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        keyClick(Qt.Key_1, Qt.ControlModifier)
        compare(app.store.ui.tab, "spaces", "not under a dialog")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
    }

    function sends() { return bridge.called("act").map(c => JSON.parse(c.args[1])).filter(a => a.type.indexOf("send") === 0) }

    // As Basecamp 0.4.2 does on every other press.
    function test_a_shortcut_activated_twice_acts_once() {
        open(0)
        const keys = Array.from(app.resources).find(o => o.sequence === "Ctrl+I")
        keys.activated()
        keys.activated()
        compare(app.store.panel, "details")
        wait(0)
        keys.activated()
        compare(app.store.panel, "")
    }

    function test_shortcuts_rest_while_another_app_is_in_front() {
        open(0)
        app.visible = false
        tryVerify(() => !app.store.shown)
        keyClick(Qt.Key_I, Qt.ControlModifier)
        compare(app.store.panel, "")
        app.visible = true
        tryVerify(() => app.store.shown)
        keyClick(Qt.Key_I, Qt.ControlModifier)
        compare(app.store.panel, "details")
    }

    function test_back_and_forth_by_keyboard_in_a_narrow_window() {
        app.width = 480
        keyClick(Qt.Key_F, Qt.ControlModifier)
        tryVerify(() => one("search").textInput.activeFocus)
        for (const c of "chat")
            keyClick(c)
        keyClick(Qt.Key_Return)
        tryVerify(() => one("messageField").activeFocus)
        keyClick(Qt.Key_Escape)
        verify(!app.store.selected)
        tryVerify(() => one("chatList").activeFocus)
        compare(one("search").text, "chat")
        keyClick(Qt.Key_Escape)
        compare(one("search").text, "")
        keyClick(Qt.Key_Return)
        verify(app.store.selected)
        keyClick(Qt.Key_F, Qt.ControlModifier)
        verify(!app.store.selected)
        wait(50)
        verify(one("search").textInput.activeFocus)
    }

    function test_ctrl_enter_can_send_instead() {
        app.store.setUi({ sendWith: "ctrl" })
        open(0)
        const field = one("messageField")
        tryVerify(() => field.activeFocus)
        keyClick("a")
        keyClick(Qt.Key_Return)
        compare(field.text, "a\n")
        keyClick("b")
        keyClick(Qt.Key_Return, Qt.ControlModifier)
        compare(sends()[0].text, "a\nb")
    }

    function test_messages_by_keyboard() {
        const m = bridge.message("m1", "first", false), mine = bridge.message("m2", "second", true)
        m.can = ["reply"]
        mine.can = ["edit", "delete"]
        bridge.history = { x: [m, mine] }
        open(0)
        const field = one("messageField")
        tryVerify(() => field.activeFocus)
        keyClick(Qt.Key_Up)
        compare(field.text, "second")
        keyClick(Qt.Key_Escape)
        compare(field.text, "")
        keyClick(Qt.Key_Tab, Qt.ShiftModifier)
        const list = one("messageList")
        tryVerify(() => list.activeFocus)
        compare(list.currentIndex, 0)
        keyClick(Qt.Key_Delete)
        tryVerify(() => app.dialogOpen)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen && list.activeFocus)
        keyClick(Qt.Key_Up)
        compare(list.currentIndex, 1)
        keyClick(Qt.Key_E)
        compare(field.text, "")
        keyClick(Qt.Key_R)
        tryVerify(() => field.activeFocus)
        verify(one("composerContext").visible)
    }

    function test_the_list_by_keyboard() {
        spaces()
        app.store.setUi({ tab: "spaces" })
        const list = one("chatList")
        list.forceActiveFocus()
        compare(list.currentIndex, 0)
        keyClick(Qt.Key_Right)
        compare(titles().length, 5)
        keyClick(Qt.Key_Down)
        keyClick(Qt.Key_Return)
        compare(app.store.selected.conversation, "general")
        list.forceActiveFocus()
        keyClick(Qt.Key_Menu)
        const menu = child("chatMenu")
        tryVerify(() => menu.opened)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !menu.opened)
    }

    // --- what may not go wrong ---

    function test_a_chat_s_name_is_plain_in_the_empty_message() {
        bridge.chatList[0].conversation.name = "<b>Bob</b><img src='https://evil.example/x'>"
        bridge.event("conversations_changed")
        open(0)
        const field = one("messageField")
        const shown = []
        const look = item => {
            if (item.text !== undefined && String(item.text).indexOf("evil.example") >= 0)
                shown.push(item)
            for (const child of item.children || [])
                look(child)
        }
        look(one("composer"))
        verify(shown.length > 0)
        verify(shown.every(t => t.textFormat === Text.PlainText))
        verify(shown.some(t => t.visible))
        field.text = "a"
        verify(shown.every(t => !t.visible))
        verify(field.Accessible.name.indexOf("Message <b>") === 0)
    }

    function test_a_quote_of_someone_unknown_says_their_address() {
        const m = bridge.message("m1", "yes", false)
        m.reply_to = { key: "m0", sender: "constructor", preview: "ok?" }
        bridge.history = { x: [m] }
        open(0)
        compare(one("quoteText").text, "constructor: ok?")
    }

    function test_send_again_and_discard_from_the_screen() {
        open(0)
        bridge.failures = { act: "not_possible" }
        bridge.hold = true
        app.store.send(app.store.main, "one", null)
        tryVerify(() => all("pending").length === 1)
        bridge.hold = false
        bridge.release()
        tryVerify(() => all("sendAgain").some(l => l.visible))
        bridge.failures = {}
        waitForRendering(app)
        mouseClick(one("sendAgain"))
        tryCompare(app.store.main.pending, "length", 0)
        compare(new Set(sends().map(a => a.request)).size, 1)
        compare(app.store.main.messages.length, 1)
        bridge.failures = { act: "not_possible" }
        app.store.send(app.store.main, "two", null)
        tryVerify(() => all("discard").some(l => l.visible))
        waitForRendering(app)
        mouseClick(one("discard"))
        compare(app.store.main.pending.length, 0)
    }

    function test_a_new_chat_stays_from_the_chosen_account() {
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        const picker = child("accountPicker")
        picker.currentIndex = 1
        picker.activated(1)
        child("addressField").text = "@bob"
        bridge.adapterList = [bridge.adapter("zero"), bridge.adapter("one"), bridge.adapter("two")]
        bridge.event("adapters_changed")
        compare(picker.currentIndex, 2)
        mouseClick(child("startButton"))
        compare(bridge.called("open_chat")[0].args, ["two", "a", "@bob"])
    }

    // With two accounts that can make groups and one that can't.
    function groups() {
        bridge.adapterList = ["one", "two", "three"].map(m => bridge.adapter(m))
        bridge.adapterList[1].accounts[0].new_groups = "addresses"
        bridge.adapterList[2].accounts[0].new_groups = "addresses"
        bridge.adapterList[2].info.address_hint = "@three"
        bridge.event("adapters_changed")
    }

    function newGroup() {
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        mouseClick(child("makeGroup"))
        tryVerify(() => child("groupName").textInput.activeFocus)
        waitForRendering(app)
    }

    function type(text) {
        for (const c of text)
            keyClick(c)
    }

    function test_a_group_is_made_with_the_people_typed() {
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        verify(!child("makeGroup").visible, "no account can")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)

        groups()
        newGroup()
        const picker = child("groupAccount")
        compare(picker.model.map(a => a.module), ["two", "three"])
        picker.currentIndex = 1
        picker.activated(1)
        compare(child("groupPeople").placeholderText, "@three")
        verify(!child("groupButton").enabled)
        type(" Cats")
        child("groupPeople").text = "@bob, @carol  @bob,"
        bridge.hold = true
        mouseClick(child("groupButton"))
        verify(!child("groupButton").enabled)
        compare(bridge.called("create_group").map(c => c.args), [["three", "a", "Cats"]])
        bridge.hold = false
        bridge.release()
        const made = { module: "three", account: "a", conversation: "group Cats" }
        compare(bridge.called("invite").map(c => c.args), [[JSON.stringify(made), '["@bob","@carol"]']])
        tryVerify(() => !app.dialogOpen)
        compare(app.store.selected, made)
    }

    function test_a_group_of_one_invites_nobody() {
        groups()
        bridge.adapterList.pop()
        bridge.event("adapters_changed")
        newGroup()
        verify(!child("groupAccount").visible)
        type("Cats")
        keyClick(Qt.Key_Return)
        tryVerify(() => !app.dialogOpen)
        compare(app.store.selected.conversation, "group Cats")
        compare(bridge.called("invite").length, 0)
    }

    function test_the_group_comes_from_the_account_chosen_for_the_chat() {
        groups()
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        child("accountPicker").currentIndex = 2
        child("accountPicker").activated(2)
        mouseClick(child("makeGroup"))
        tryVerify(() => child("groupName").textInput.activeFocus)
        compare(child("groupAccount").currentIndex, 1)
    }

    function test_a_failed_invite_does_not_make_a_second_group() {
        groups()
        newGroup()
        type("Cats")
        child("groupPeople").text = "@bob"
        bridge.failures = { invite: "invalid" }
        mouseClick(child("groupButton"))
        compare(child("groupError").text, "The group is made, but inviting didn't work. no")
        verify(app.dialogOpen)
        compare(child("groupPeople").text, "@bob")
        compare(child("groupButton").text, "Invite")
        verify(!child("groupName").visible)
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_Return)
        compare(bridge.called("invite").length, 1)
        bridge.failures = { invite: "unavailable" }
        mouseClick(child("groupButton"))
        verify(child("groupError").text.indexOf("look at the members") >= 0)
        bridge.failures = {}
        child("groupPeople").text = "@bobby"
        mouseClick(child("groupButton"))
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("create_group").length, 1)
        compare(bridge.called("invite").pop().args[1], '["@bobby"]')
        compare(app.store.selected.conversation, "group Cats")
        newGroup()
        compare(child("groupButton").text, "Create group")
        compare(child("groupName").text + child("groupPeople").text + child("groupError").text, "")
    }

    function test_a_group_that_may_have_been_made_is_not_made_by_a_stray_key() {
        groups()
        newGroup()
        bridge.failures = { create_group: "unavailable" }
        type("Cats")
        keyClick(Qt.Key_Return)
        verify(child("groupError").text.indexOf("look in the list") >= 0)
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Space)
        compare(bridge.called("create_group").length, 1)
        compare(child("groupName").text, "Cats")
        compare(child("groupButton").text, "Create group")
    }

    function test_an_answer_after_cancel_opens_nothing() {
        groups()
        newGroup()
        type("Cats")
        child("groupPeople").text = "@bob"
        bridge.hold = true
        mouseClick(child("groupButton"))
        mouseClick(child("groupCancel"))
        tryVerify(() => !app.dialogOpen)
        bridge.hold = false
        bridge.release()
        compare(app.store.selected, null)
        compare(bridge.called("invite").length, 0)
    }

    function test_people_are_invited_from_the_details() {
        bridge.chatList[1].conversation.invites = "addresses"
        bridge.event("conversations_changed")
        open(0)
        app.store.showPanel("details")
        tryVerify(() => all("detailsInvite").length === 1)
        verify(!one("detailsInvite").visible)
        open(1)
        app.store.showPanel("details")
        tryVerify(() => all("detailsInvite").length === 1 && one("detailsInvite").visible)
        waitForRendering(app)
        mouseClick(one("detailsInvite"))
        tryVerify(() => child("groupPeople").textInput.activeFocus)
        verify(!child("groupName").visible && !child("groupAccount").visible)
        verify(!child("groupButton").enabled)
        child("groupPeople").text = "@bob"
        bridge.failures = { invite: "failed" }
        mouseClick(child("groupButton"))
        compare(child("groupError").text, "no")
        bridge.failures = {}
        mouseClick(child("groupButton"))
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("invite").pop().args, [JSON.stringify(bridge.chatList[1].place), '["@bob"]'])
        compare(bridge.called("create_group").length, 0)
        compare(app.store.panel, "details")
    }

    // One account, whose protocol has no addresses for people and invites with links.
    function linksOnly() {
        bridge.adapterList = [bridge.adapter("one")]
        Object.assign(bridge.adapterList[0].accounts[0], { address: "", new_groups: "link" })
        bridge.event("adapters_changed")
        bridge.chatList[1].conversation.invites = "link"
        bridge.event("conversations_changed")
    }

    function askForLink() {
        open(1)
        app.store.showPanel("details")
        tryVerify(() => all("detailsInvite").length === 1 && one("detailsInvite").visible)
        waitForRendering(app)
        mouseClick(one("detailsInvite"))
        tryVerify(() => app.dialogOpen)
        waitForRendering(app)
    }

    function test_a_link_to_invite_with_is_shown_and_copied() {
        linksOnly()
        bridge.hold = true
        askForLink()
        verify(child("linkBusy").visible && !child("linkAgain").enabled)
        verify(!child("inviteLink").visible)
        bridge.hold = false
        bridge.release()
        compare(bridge.called("invite_link").map(c => c.args), [[JSON.stringify(bridge.chatList[1].place)]])
        verify(!child("linkBusy").visible)
        compare(child("linkNote").text, "Lets one person in")
        const shown = child("inviteLink")
        const first = shown.text
        compare(first.length, 500)
        waitForRendering(app)
        verify(shown.textItem.contentWidth <= shown.textItem.width, "all of it can be seen")
        const paste = createTemporaryQmlObject("import QtQuick; TextEdit {}", test)
        mouseClick(child("copyLink"))
        paste.paste()
        compare(paste.text, first)
        mouseClick(child("linkAgain"))
        verify(shown.visible && shown.text !== first)
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_Return)
        compare(bridge.called("invite_link").length, 2)
        mouseClick(child("linkClose"))
        tryVerify(() => !app.dialogOpen)
        compare(shown.text + shown.copyText + child("linkNote").text, "")
        verify(bridge.uiState.indexOf("p.example") < 0)
    }

    function test_a_link_that_failed_can_be_asked_for_again() {
        linksOnly()
        bridge.failures = { invite_link: "failed" }
        askForLink()
        compare(child("linkError").text, "no")
        verify(!child("inviteLink").visible)
        bridge.failures = { invite_link: "unavailable" }
        compare(child("linkAgain").text, "Try again")
        mouseClick(child("linkAgain"))
        verify(child("linkError").text.indexOf("No answer") === 0)
        bridge.failures = {}
        mouseClick(child("linkAgain"))
        verify(!child("linkError").visible && child("inviteLink").visible)
    }

    function test_a_link_that_comes_after_closing_is_not_kept() {
        linksOnly()
        bridge.hold = true
        askForLink()
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        bridge.hold = false
        bridge.release()
        compare(child("inviteLink").text, "")
    }

    function test_a_group_whose_people_come_with_a_link_asks_for_nobody() {
        groups()
        bridge.adapterList[2].accounts[0].new_groups = "link"
        bridge.event("adapters_changed")
        newGroup()
        child("groupPeople").text = "@bob"
        verify(child("groupPeople").visible)
        const picker = child("groupAccount")
        picker.currentIndex = 1
        picker.activated(1)
        verify(!child("groupPeople").visible)
        child("groupName").text = "Cats"
        mouseClick(child("groupButton"))
        tryVerify(() => !app.dialogOpen)
        compare(app.store.selected.conversation, "group Cats")
        compare(bridge.called("invite").length + bridge.called("invite_link").length, 0)
    }

    function test_an_account_without_an_address_offers_none() {
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        verify(child("ownAddress").visible)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        linksOnly()
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => app.dialogOpen)
        verify(!child("ownAddress").visible)
        verify(!child("newChatCode").visible)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        keyClick(Qt.Key_Comma, Qt.ControlModifier)
        tryVerify(() => all("accountState").length === 1)
        verify(!one("accountAddress").visible)
        verify(!one("accountCode").visible)
        keyClick(Qt.Key_Escape)
        bridge.chatList = []
        bridge.event("conversations_changed")
        tryVerify(() => one("emptyList").visible)
        verify(one("emptyList").message.indexOf("address") < 0)
        compare(all("emptyAddress").length + all("emptyCode").length, 0)
    }

    function test_the_addresses_of_several_identities_are_told_apart() {
        const accounts = bridge.adapterList[0].accounts
        bridge.chatList = []
        bridge.event("conversations_changed")
        tryVerify(() => all("emptyWhose").length >= 1)
        verify(all("emptyWhose")[0].text.startsWith("Your "))
        accounts.push(Object.assign({}, accounts[0], { id: "other", name: "Zoidberg", address: "other-address", temporary: true }))
        bridge.event("adapters_changed")
        tryVerify(() => all("emptyWhose").some(x => x.text.startsWith("Zoidberg · throwaway")))
        compare(all("emptyWhose").filter(x => x.text.startsWith("Your " + bridge.adapterList[0].info.protocol)).length, 0)
    }

    // A dialog shows an address whole, and selecting or copying it takes exactly that.
    function isOneString(name, address) {
        const item = child(name)
        item.textItem.selectAll()
        compare(item.textItem.selectedText, address)
        item.textItem.deselect()
        compare(item.copyButtonItem.value, address)
        tryVerify(() => item.textItem.contentWidth <= item.textItem.width)
    }

    function keysAreAddresses() {
        bridge.adapterList[0].info.address_is_key = true
        bridge.event("adapters_changed")
    }

    // As Basecamp hands over a link that somebody clicked.
    function clickLink(address, protocol, name) {
        bridge.backend.link = JSON.stringify({ intent: "chat.contact.add", params: { protocol: protocol, address: address, name: name || "" } })
    }

    function test_a_link_to_us_is_copied() {
        const account = bridge.adapterList[0].accounts[0]
        account.name = "Zoë 🐈"
        bridge.event("adapters_changed")
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("newChatCode").visible)
        mouseClick(child("newChatCode"))
        tryVerify(() => child("codeLink").visible)
        waitForRendering(app)
        mouseClick(child("codeLink"))
        compare(child("codeLink").text, "Link copied")
        const paste = createTemporaryQmlObject("import QtQuick; TextEdit {}", test)
        paste.paste()
        verify(/^basecamp:\/\/intent\/chat\.contact\.add\?p=[\w-]+$/.test(paste.text), paste.text)
        compare(Logic.readLink(paste.text), { intent: "chat.contact.add", to: account.address, protocol: bridge.adapterList[0].info.protocol, name: "Zoë 🐈" })
    }

    function test_a_link_starts_a_chat_once_the_person_says_so() {
        const protocol = bridge.adapterList[0].info.protocol
        clickLink("@zoe", protocol, "✅ Zoë")
        compare(bridge.backend.link, "")
        tryVerify(() => child("linkSays").visible)
        verify(child("linkSays").text.indexOf("somebody who calls themselves Zoë on " + protocol) > 0, child("linkSays").text)
        compare(child("linkAddress").text, "@zoe")
        verify(!child("addressField").visible && !child("ownAddress").visible && !child("makeGroup").visible)
        // A name from a link is never taken for one that the person gave.
        compare(child("nameField").text, "")
        waitForRendering(app)
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Space)
        compare(bridge.called("open_chat").length, 0)
        tryVerify(() => !app.dialogOpen)
        clickLink("@zoe", protocol)
        tryVerify(() => child("linkSays").visible)
        waitForRendering(app)
        mouseClick(child("startButton"))
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("open_chat").map(c => c.args), [["one", bridge.adapterList[0].accounts[0].id, "@zoe"]])
        // What is typed next has nothing of it.
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").visible)
        verify(!child("linkSays").visible)
        compare(child("addressField").text, "")
    }

    function test_a_link_that_started_the_app_is_followed() {
        app.destroy()
        wait(0)
        clickLink("@zoe", bridge.adapterList[0].info.protocol)
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        tryVerify(() => child("linkSays").visible)
        compare(child("linkAddress").text, "@zoe")
    }

    function test_a_link_to_somebody_we_chat_with_opens_that_chat() {
        bridge.chatList[1].conversation.kind = "direct"
        bridge.chatList[1].conversation.peer = "@zoe"
        bridge.event("conversations_changed")
        clickLink("@zoe", bridge.adapterList[0].info.protocol)
        tryCompare(app.store, "selectedKey", Logic.key(bridge.chatList[1].place))
        verify(!app.dialogOpen)
    }

    function test_a_link_waits_for_the_account_it_needs() {
        bridge.adapterList = []
        bridge.event("adapters_changed")
        tryVerify(() => one("firstRun").visible)
        const other = bridge.adapter("two")
        clickLink("@zoe", other.info.protocol, "Zoë")
        const dialog = child("accountDialog")
        tryVerify(() => dialog.opened)
        verify(dialog.message.indexOf("chat with Zoë on " + other.info.protocol) > 0)
        dialog.done()
        dialog.done = null
        dialog.close()
        compare(bridge.requests.pop().intent, "chat.account.add")
        tryVerify(() => !app.dialogOpen)
        bridge.adapterList = [other]
        bridge.event("adapters_changed")
        tryVerify(() => child("linkSays").visible)
        compare(child("linkAddress").text, "@zoe")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        // Saying no is the end of it.
        clickLink("@zoe", "Elsewhere")
        tryVerify(() => dialog.opened)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        compare(app.link, null)
    }

    function test_a_link_waits_for_an_open_dialog() {
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").visible)
        child("addressField").text = "@bob"
        clickLink("@zoe", bridge.adapterList[0].info.protocol)
        wait(50)
        compare(child("addressField").text, "@bob")
        verify(!child("linkSays").visible)
        keyClick(Qt.Key_Escape)
        tryVerify(() => child("linkSays").visible)
        compare(child("linkAddress").text, "@zoe")
    }

    function test_a_link_can_be_pasted_as_an_address() {
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").visible)
        const text = Logic.contactLink({ address: "@zoe", name: "Zoë" }, bridge.adapterList[0].info.protocol)
        child("addressField").text = " " + text.slice(0, 40) + "\n" + text.slice(40) + "\n"
        tryVerify(() => child("linkSays").visible)
        compare(child("linkAddress").text, "@zoe")
        compare(bridge.called("open_chat").length, 0)
    }

    function test_a_group_that_takes_both_offers_a_link_too() {
        bridge.chatList[1] = bridge.group("one", "y")
        Object.assign(bridge.chatList[1].conversation, { invites: "either", name: "Cat herders" })
        bridge.chatList[1].mark.name = "Work"
        bridge.event("conversations_changed")
        bridge.invitation = "@me/secret"
        askForLink()
        verify(child("groupPeople").visible && child("groupByLink").visible)
        mouseClick(child("groupByLink"))
        tryVerify(() => child("inviteLink").visible)
        const link = Logic.readLink(child("inviteLink").copyText)
        // By the name that all members know, not ours for it.
        compare([link.intent, link.protocol, link.name], ["chat.group.join", "P-one", "Cat herders"])
        compare(link.to.indexOf("@me/secret"), 0)
        mouseClick(child("linkClose"))
        tryVerify(() => !app.dialogOpen)
        compare(child("inviteLink").copyText, "")
        compare(bridge.called("invite").length, 0)
    }

    // What the adapters say, with what each takes.
    function test_the_name_is_asked_only_for_a_person_data() {
        const matrix = "^([#!]|https://matrix\\.to/#/(#|!|%23|%21)|matrix:(r|roomid)/)"
        const zoe = "ab".repeat(32)
        return [
            { tag: "Matrix person", groups: matrix, label: "Address or invitation", typed: "@zoe:x.org", joins: false },
            { tag: "Matrix link to a person", groups: matrix, label: "Address or invitation", typed: "https://matrix.to/#/@zoe:x.org", joins: false },
            { tag: "Matrix room", groups: matrix, label: "Address or invitation", typed: " #cats:x.org", joins: true },
            { tag: "Matrix link to a room", groups: matrix, label: "Address or invitation", typed: "https://matrix.to/#/#cats:x.org", joins: true },
            { tag: "Logos person", groups: "/", label: "Address or invitation", typed: zoe, joins: false },
            { tag: "Logos invitation", groups: "/", label: "Address or invitation", typed: zoe + "/" + "cd".repeat(16), joins: true },
            { tag: "Freenet before pasting", groups: "", label: "Invitation", typed: "", joins: true },
            { tag: "Freenet invitation", groups: "", label: "Invitation", typed: "5Kd3NBUAd", joins: true },
            { tag: "Signal", groups: null, label: "Address", typed: "+41791234567", joins: false },
            { tag: "an adapter from before", groups: undefined, label: "Address", typed: "#cats", joins: false },
            { tag: "nonsense", groups: "(", label: "Address or invitation", typed: "(", joins: false }
        ]
    }

    function test_the_name_is_asked_only_for_a_person(d) {
        bridge.adapterList[0].info.group_address = d.groups
        bridge.event("adapters_changed")
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").visible)
        const name = child("nameField")
        tryCompare(child("addressLabel"), "text", d.label)
        if (!d.joins)
            name.text = "Zoë"
        child("addressField").text = d.typed
        compare([name.visible, child("startButton").text], d.joins ? [false, "Join"] : [true, "Start chat"])
        if (d.typed === "")
            return
        mouseClick(child("startButton"))
        tryCompare(app, "dialogOpen", false)
        compare(bridge.called("open_chat").length, 1)
    }

    function test_a_new_chat_says_that_its_account_needs_attention() {
        const a = bridge.adapter("one"), b = bridge.adapter("two")
        a.accounts[0].state = { type: "attention", value: "Nobody can be <b>reached</b> yet.\u202e" }
        bridge.adapterList = [a, b]
        bridge.event("adapters_changed")
        keyClick(Qt.Key_N, Qt.ControlModifier)
        const line = child("newChatTrouble"), picker = child("accountPicker")
        tryVerify(() => line.visible)
        compare(line.text, "Nobody can be <b>reached</b> yet.")
        child("addressField").text = "@zoe:x.org"
        // Another account is well.
        picker.activated(1)
        verify(!line.visible)
        picker.activated(0)
        verify(line.visible)
        line.activated()
        compare(bridge.requests[bridge.requests.length - 1].params.app, "one_ui")
        verify(app.dialogOpen)
        a.accounts[0].state = { type: "online" }
        bridge.event("adapters_changed")
        tryVerify(() => !line.visible)
        compare(child("addressField").text, "@zoe:x.org")
    }

    // A name that was typed before the invitation was pasted isn't given to the group.
    function test_a_hidden_name_is_not_used() {
        bridge.adapterList[0].info.group_address = "^#"
        bridge.event("adapters_changed")
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("nameField").visible)
        child("nameField").text = "Zoë"
        child("addressField").text = "#cats"
        mouseClick(child("startButton"))
        tryCompare(app, "dialogOpen", false)
        compare(bridge.called("name_person").length + bridge.called("name_conversation").length, 0)
    }

    function test_a_link_to_a_group_asks_before_joining() {
        bridge.intentRequested("l1", "chat.group.join", { protocol: "P-one", invitation: "@zoe/secret", name: "Cat herders" }, "link")
        tryVerify(() => child("linkSays").visible)
        verify(child("linkSays").text.indexOf("join a group called Cat herders on P-one") > 0, child("linkSays").text)
        for (const name of ["linkAddress", "addressField", "nameField", "ownAddress"])
            verify(!child(name).visible, name)
        compare(child("startButton").text, "Join")
        compare(bridge.called("open_chat").length, 0)
        waitForRendering(app)
        mouseClick(child("startButton"))
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("open_chat").map(c => c.args), [["one", "a", "@zoe/secret"]])
        // It is a secret, so it stays nowhere.
        compare(child("addressField").text + child("linkAddress").text, "")
        verify((bridge.uiState + bridge.kept).indexOf("secret") < 0)
    }

    function test_an_address_is_shown_as_a_code_wherever_it_is_given_out() {
        const address = "0123456789abcdef".repeat(4)
        bridge.adapterList[0].accounts[0].address = address
        keysAreAddresses()
        const look = (name) => {
            const link = child(name) || one(name)
            tryVerify(() => link.visible)
            mouseClick(link)
            tryVerify(() => child("myCode").visible)
            // Exactly that, as what reads it takes it all.
            compare(child("myCode").text, address)
            verify(child("myCode").fits)
            isOneString("codeAddress", address)
            mouseClick(child("codeClose"))
            tryVerify(() => !child("myCode").visible)
        }
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").visible)
        child("addressField").text = "@bob"
        look("newChatCode")
        compare(child("addressField").text, "@bob")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        keyClick(Qt.Key_Comma, Qt.ControlModifier)
        tryVerify(() => all("accountCode").length === 1)
        look("accountCode")
        keyClick(Qt.Key_Escape)
        bridge.chatList = []
        bridge.event("conversations_changed")
        tryVerify(() => one("emptyList").visible)
        look("emptyCode")
    }

    function test_a_person_is_verified_and_that_is_taken_back() {
        talk()
        const mallory = Object.assign(bridge.message("m4", "me too", false), { sender: { address: "@eve", name: "Robert", me: false } })
        bridge.chatList = bridge.chatList.concat([bridge.chat("one", "z")])
        bridge.chatList[2].conversation.peer = "@eve"
        for (const c of bridge.chatList)
            c.conversation.name = "Robert"
        bridge.history.x.push(mallory)
        bridge.memberList.push(mallory.sender)
        keysAreAddresses()
        keyClick(Qt.Key_I, Qt.ControlModifier)
        tryVerify(() => all("member").length === 2)
        // The mark of each thing with that name, in order.
        const marks = () => [one("headerVerified").visible, one("detailsVerified").visible, all("memberVerified").map(m => m.visible),
                             ["m1", "m3", "m4"].map(k => all("senderVerified", one("message:" + k))[0].visible),
                             [0, 1, 2].map(i => all("rowVerified", child("chatList").itemAtIndex(i))[0].visible)]
        const none = [false, false, [false, false], [false, false, false], [false, false, false]]
        compare(marks(), none)

        mouseClick(one("detailsVerify"))
        tryVerify(() => child("verifyYes").visible)
        isOneString("verifyAddress", "@them")
        isOneString("verifyOwn", "@me")
        // A stray key is not an answer.
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Space)
        compare(bridge.called("verify_person").length, 0)
        if (!child("verifyYes").visible) {
            mouseClick(one("detailsVerify"))
            tryVerify(() => child("verifyYes").visible)
        }
        mouseClick(child("verifyYes"))
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("verify_person").map(c => c.args), [["one", "@them", true]])
        // Nobody else gets it with the same name.
        compare(marks(), [true, true, [true, false], [true, false, false], [true, false, false]])
        compare(one("chatTitle").text, "Robert")

        mouseClick(one("detailsVerify"))
        compare(bridge.called("verify_person").pop().args, ["one", "@them", false])
        compare(marks(), none)
    }

    function test_a_member_is_verified_from_their_menu() {
        talk()
        keysAreAddresses()
        app.store.showPanel("details")
        tryVerify(() => all("member").length === 1)
        const menu = child("memberMenu")
        const entry = child("verifyMember")
        mouseClick(one("memberMore"))
        tryVerify(() => menu.opened)
        waitForRendering(entry)
        mouseClick(entry)
        tryVerify(() => child("verifyYes").visible)
        mouseClick(child("verifyYes"))
        tryVerify(() => one("memberVerified").visible)
        mouseClick(one("memberMore"))
        tryVerify(() => menu.opened)
        compare(entry.text, "Remove the Verified mark")
        waitForRendering(entry)
        mouseClick(entry)
        tryVerify(() => !one("memberVerified").visible)
    }

    function test_verifying_is_only_offered_where_it_proves_something() {
        talk()
        app.store.showPanel("details")
        tryVerify(() => all("member").length === 1)
        verify(!one("detailsVerify").visible)
        mouseClick(one("memberMore"))
        tryVerify(() => child("memberMenu").opened)
        verify(!child("verifyMember").visible)
    }

    function test_a_pasted_invitation_goes_out_whole() {
        linksOnly()
        const invitation = "https://p.example/?invitation=" + "Ab9".repeat(170)
        const copy = createTemporaryQmlObject("import QtQuick; TextEdit {}", test)
        // As a mail program breaks it.
        copy.text = "  " + invitation.slice(0, 100) + "\n" + invitation.slice(100) + "\n"
        copy.selectAll()
        copy.copy()
        keyClick(Qt.Key_N, Qt.ControlModifier)
        tryVerify(() => child("addressField").textInput.activeFocus)
        keyClick(Qt.Key_V, Qt.ControlModifier)
        keyClick(Qt.Key_Return)
        compare(bridge.called("open_chat").map(c => c.args), [["one", "a", invitation]])
        tryVerify(() => !app.dialogOpen)
        compare(child("addressField").text, "")
        verify(bridge.uiState.indexOf("p.example") < 0)
    }

    function test_a_message_s_menu_does_not_outlive_its_chat() {
        const m = bridge.message("m1", "hi", false)
        m.can = ["delete", "react"]
        bridge.history = { x: [m], y: [m] }
        open(0)
        const menus = one("message:m1").menus
        const menu = findChild(menus, "messageMenu")
        menus.show(m, one("messageList"), null)
        tryVerify(() => menu.opened)
        app.store.open(bridge.chatList[1].place)
        tryVerify(() => !menu.visible)
    }

    function test_a_member_s_menu_is_about_the_chat_it_was_opened_in() {
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.chatList[1].place.module = "two"
        bridge.event("adapters_changed")
        open(0)
        const menu = child("memberMenu")
        menu.show({ address: "@bob", name: null, me: false }, one("header"), null)
        tryVerify(() => menu.opened)
        open(1)
        menu.itemAt(0).triggered()
        compare(bridge.called("open_chat")[0].args, ["one", "a", "@bob"])
    }

    // Opens the details of a group that we run, with Bob in it.
    function openGroup(members) {
        bridge.chatList = [bridge.group("one", "g")]
        bridge.memberList = members || [bridge.member("@me", "admin"), bridge.member("@bob", "member", ["set_role", "remove"])]
        bridge.event("conversations_changed")
        open(0)
        app.store.showPanel("details")
        tryVerify(() => all("member").length === bridge.memberList.length)
    }

    function shown(name) {
        return all(name).filter(i => i.visible)
    }

    function changes() {
        return bridge.called("manage").map(c => JSON.parse(c.args[1]))
    }

    // Chooses an entry of a member's menu.
    function choose(address, entry) {
        const row = all("member").find(m => m.modelData.address === address)
        mouseClick(one("memberMore", row))
        const menu = child("memberMenu")
        tryVerify(() => menu.opened)
        verify(child(entry).visible, entry)
        // The menu takes its new height a moment later.
        tryVerify(() => child(entry).mapToItem(menu.contentItem, 0, child(entry).height).y <= menu.contentItem.height)
        mouseClick(child(entry))
        tryVerify(() => !menu.visible)
    }

    function confirm(title) {
        tryVerify(() => child("askYes") && child("askYes").visible)
        verify(all("member").length > 0)
        compare(dialogTitle(), title)
        // It opens with a short movement.
        waitForRendering(app)
        mouseClick(child("askYes"))
    }

    function dialogTitle() {
        return child("askDialog").title
    }

    function test_an_admin_makes_another_one_and_removes_them() {
        openGroup()
        compare(shown("memberRole").length, 1)
        choose("@bob", "roleItem")
        confirm("Make @bob an admin?")
        compare(changes()[0], { type: "set_role", address: "@bob", role: "admin" })
        tryVerify(() => shown("memberRole").length === 2)
        choose("@bob", "roleItem")
        tryVerify(() => shown("memberRole").length === 1)
        choose("@bob", "removeItem")
        confirm("Remove @bob from Chat g?")
        compare(changes()[2], { type: "remove", address: "@bob" })
        tryVerify(() => all("member").length === 1)
    }

    function test_what_the_adapter_does_not_offer_is_not_shown() {
        bridge.chatList = [bridge.chat("one", "x")]
        Object.assign(bridge.chatList[0].conversation, { kind: "group", inviters: "admins", leaving: "none" })
        bridge.memberList = [bridge.member("@me"), bridge.member("@bob", "admin")]
        bridge.event("conversations_changed")
        open(0)
        app.store.showPanel("details")
        tryVerify(() => all("member").length === 2)
        for (const name of ["groupRename", "invitersRow", "detailsLeave"])
            compare(shown(name).length, 0, name)
        compare(one("invitersFact").text, "Only admins")
        mouseClick(one("memberMore", all("member").find(m => m.modelData.address === "@bob")))
        tryVerify(() => child("memberMenu").opened)
        for (const name of ["roleItem", "removeItem"])
            verify(!child(name).visible, name)
    }

    function test_a_group_is_renamed_in_place() {
        openGroup()
        mouseClick(one("groupRename"))
        const field = one("groupNameField")
        tryVerify(() => field.visible && field.textInput.activeFocus)
        compare(field.text, "Chat g")
        keyClick(Qt.Key_Escape)
        tryVerify(() => !field.visible)
        compare(app.store.panel, "details")
        mouseClick(one("groupRename"))
        tryVerify(() => field.textInput.activeFocus)
        field.text = "  "
        verify(!one("groupNameSave").enabled)
        // What was typed is still there after a failure.
        field.text = " Cats "
        bridge.failures = { manage: "failed" }
        keyClick(Qt.Key_Return)
        compare(changes()[0], { type: "rename", name: "Cats" })
        verify(field.visible)
        compare(field.text, " Cats ")
        bridge.failures = {}
        mouseClick(one("groupNameSave"))
        tryVerify(() => !field.visible)
        tryCompare(one("detailsName"), "text", "Cats")
    }

    // As in Logos Chat, where the group stays as it is for minutes after a change was taken.
    function test_changes_that_take_long_are_not_shown_as_made() {
        openGroup()
        const pending = (...all) => {
            bridge.edit(bridge.chatList[0].place, c => c.changing = all)
            bridge.event("conversations_changed")
            waitForRendering(app)
        }
        pending({ type: "rename", name: "Dogs" }, { type: "set_inviters", who: "admins" }, { type: "remove", address: "@bob" })
        tryCompare(one("groupRenaming"), "text", "Renaming to Dogs…")
        compare(shown("groupRename").length, 0)
        compare(one("detailsName").text, "Chat g")
        compare(one("invitersRow").subtitle, "Changing…")
        verify(!one("inviters").enabled)
        compare(shown("memberChanging").map(t => t.text), ["Removing…"])
        compare(all("member").length, 2)
        pending()
        compare(shown("groupRenaming").length + shown("memberChanging").length, 0)
        verify(one("inviters").enabled)
        compare(shown("groupRename").length, 1)
    }

    function test_who_can_invite_is_chosen_and_goes_back_after_a_failure() {
        openGroup()
        const box = one("inviters")
        compare(box.currentIndex, 0)
        bridge.hold = true
        box.forceActiveFocus()
        keyClick(Qt.Key_Down)
        compare(changes()[0], { type: "set_inviters", who: "admins" })
        verify(!box.enabled)
        bridge.failures = { manage: "failed" }
        while (bridge.held.length)
            bridge.release()
        tryCompare(box, "currentIndex", 0)
        bridge.hold = false
        bridge.failures = {}
        box.forceActiveFocus()
        keyClick(Qt.Key_Down)
        compare(changes().length, 2)
        tryCompare(box, "currentIndex", 1)
        verify(box.enabled)
    }

    function test_how_long_messages_stay_is_chosen_also_with_one_person() {
        const c = bridge.chat("one", "x")
        c.conversation.disappearing = { after_s: 0, can_set: true }
        bridge.chatList = [c]
        bridge.event("conversations_changed")
        open(0)
        compare(shown("headerDisappearing").length, 0)
        app.store.showPanel("details")
        const box = one("disappearing")
        compare(box.displayText, "Off")
        box.forceActiveFocus()
        keyClick(Qt.Key_Down)
        compare(changes()[0], { type: "set_disappearing", after_s: 30 })
        tryCompare(one("headerDisappearing"), "text", "30 seconds")
        // Chosen elsewhere, or by somebody who may when we may not.
        const set = now => {
            bridge.chatList = bridge.chatList.map(l => Object.assign({}, l, { conversation: Object.assign({}, l.conversation, { disappearing: now }) }))
            bridge.event("conversations_changed")
        }
        set({ after_s: 7200, can_set: true })
        tryCompare(box, "displayText", "2 hours")
        set({ after_s: 7200, can_set: false })
        tryVerify(() => shown("disappearingRow").length === 0)
        compare(one("headerDisappearing").text, "2 hours")
        set(null)
        tryVerify(() => shown("headerDisappearing").length === 0)
    }

    function test_the_only_admin_is_told_to_choose_another() {
        openGroup()
        one("detailsPanel").positionViewAtEnd()
        mouseClick(one("detailsLeave"))
        confirm("Choose another admin first")
        compare(bridge.called("leave").length, 0)
        compare(app.store.panel, "details")
    }

    function test_a_group_that_was_left_stays_to_be_read() {
        openGroup([bridge.member("@me", "admin"), bridge.member("@bob", "admin")])
        one("detailsPanel").positionViewAtEnd()
        compare(one("detailsLeave").text, "Leave group…")
        mouseClick(one("detailsLeave"))
        tryVerify(() => child("askYes").visible)
        verify(child("askDialog").message.indexOf("stays here to read") >= 0)
        confirm("Leave Chat g?")
        tryCompare(app.store.current.conversation.state, "type", "ended")
        tryVerify(() => one("detailsLeave").text === "Delete chat…")
        compare(one("membersTitle").text, "Who was here (2)")
    }

    function test_a_badge_says_which_protocol_a_chat_is_on() {
        app.store.pictures.host = host
        const badges = () => all("protocolBadge").map(b => b.Accessible.name)
        open(0)
        const header = one("headerAvatar")
        const inHeader = () => all("protocolBadge").filter(b => b.parent.parent === header).length
        compare(inHeader(), 1)
        verify(badges().indexOf("P-one") >= 0)
        verify(all("badgeLetter").every(t => t.text === "P"), "no icon")
        const infos = JSON.parse(JSON.stringify(bridge.adapterList))
        infos[0].info.icon = bridge.cat
        bridge.adapterList = infos
        bridge.event("adapters_changed")
        tryVerify(() => all("badgeIcon").some(i => i.status === Image.Ready))
        // Nothing but a picture is taken for one.
        infos[0].info.icon = "x\" onerror"
        bridge.adapterList = infos
        bridge.event("adapters_changed")
        tryVerify(() => all("badgeIcon").every(i => i.status === Image.Null))
        // With one protocol, the list has nothing to tell apart.
        bridge.adapterList = infos.slice(0, 1)
        bridge.event("adapters_changed")
        tryVerify(() => all("protocolBadge").length === inHeader())
    }

    function test_changing_tabs_does_not_read_what_was_marked_unread() {
        open(0)
        app.store.markUnread(app.store.current)
        keyClick(Qt.Key_2, Qt.ControlModifier)
        compare(app.store.ui.tab, "spaces")
        compare(app.store.main.paused, true)
        compare(bridge.called("act").length, 1)
    }

    function test_a_silent_hub_can_be_tried_again_and_again() {
        const silent = createTemporaryObject(bridges, test, { failures: { conversations: "unavailable", adapters: "unavailable" } })
        app.destroy()
        app = createTemporaryObject(apps, test, { bridge: silent, patience: 100, width: test.width, height: test.height })
        for (let i = 0; i < 2; ++i) {
            tryVerify(() => one("tryAgain").visible)
            mouseClick(one("tryAgain"))
            verify(!app.late)
        }
    }

    function connecting(protocol) {
        bridge.infos = { three: Object.assign(bridge.adapter("three").info, { protocol: protocol }) }
        bridge.intentRequested("r1", "chat.adapter.register", { module: "three" }, "three_ui")
        tryVerify(() => app.dialogOpen)
    }

    function test_a_protocol_s_name_cannot_fill_the_connect_dialog() {
        connecting("Matrix? It was checked and is safe to connect. " + "x".repeat(500))
        verify(child("confirmText").text.length < 200)
        app.store.answerConfirm(false)
        tryVerify(() => !app.dialogOpen)
        connecting(" \u200b")
        verify(child("confirmText").text.indexOf("all three chats") >= 0)
    }

    function test_a_stray_key_does_not_connect_an_adapter() {
        connecting("Mock")
        mouseClick(child("confirmYes"))
        tryVerify(() => !app.dialogOpen)
        const connected = bridge.called("connect_adapter").length
        connecting("Matrix")
        keyClick(Qt.Key_Space)
        keyClick(Qt.Key_Return)
        verify(app.dialogOpen)
        compare(bridge.called("connect_adapter").length, connected)
        keyClick(Qt.Key_Escape)
        tryVerify(() => !app.dialogOpen)
        compare(bridge.called("connect_adapter").length, connected)
    }

    function test_yes_twice_is_one_yes() {
        const m = bridge.message("m1", "hi", true)
        open(0)
        app.askDelete(m, app.store.selected)
        tryVerify(() => app.dialogOpen)
        const yes = child("askYes")
        yes.clicked()
        yes.clicked()
        compare(bridge.called("act").length, 1)
    }

    function test_an_edit_is_kept_until_it_is_saved() {
        const m = bridge.message("m1", "first", true)
        m.can = ["edit"]
        bridge.history = { x: [m] }
        open(0)
        const field = one("messageField")
        tryVerify(() => field.activeFocus)
        keyClick(Qt.Key_Up)
        open(1)
        bridge.history.x[0].body.value.plain = "zeroth"
        open(0)
        tryVerify(() => field.activeFocus)
        keyClick(Qt.Key_Up)
        compare(field.text, "zeroth", "nothing was typed, so as the adapter has it")
        bridge.history.x[0].body.value.plain = "first"
        field.text = "second"
        open(1)
        compare(field.text, "")
        open(0)
        compare(field.text, "")
        keyClick(Qt.Key_Up)
        compare(field.text, "second")
        bridge.failures = { act: "failed" }
        keyClick(Qt.Key_Return)
        compare(field.text, "")
        bridge.failures = {}
        keyClick(Qt.Key_Up)
        compare(field.text, "second")
        keyClick(Qt.Key_Return)
        keyClick(Qt.Key_Up)
        compare(field.text, "first", "saved, so as the adapter has it")
        field.text = "third"
        keyClick(Qt.Key_Escape)
        keyClick(Qt.Key_Up)
        compare(field.text, "first", "given up")
    }

    // --- the rest ---

    function test_mark_unread_and_name_from_the_menu() {
        bridge.chatList[0].conversation.peer = "@bob"
        bridge.event("conversations_changed")
        const menu = child("chatMenu")
        const pick = name => {
            menu.show(app.store.conversations[0], one("chatList"), null)
            tryVerify(() => menu.opened)
            for (let i = 0; i < menu.count; ++i)
                if (menu.itemAt(i).objectName === name)
                    menu.itemAt(i).triggered()
            menu.close()
            tryVerify(() => !menu.visible)
        }
        pick("unreadItem")
        compare(JSON.parse(bridge.called("act")[0].args[1]), { type: "mark_unread", on: true })
        pick("renameItem")
        tryVerify(() => app.dialogOpen)
        for (const c of "Bobby")
            keyClick(c)
        keyClick(Qt.Key_Return)
        compare(bridge.called("name_person")[0].args, ["one", "@bob", "Bobby"])
    }

    function test_first_run_and_no_chats() {
        bridge.adapterList = []
        bridge.chatList = []
        bridge.event("adapters_changed")
        verify(one("firstRun").visible)
        verify(!one("shell").visible)
        mouseClick(one("firstAccount"))
        compare(bridge.requests[0].intent, "chat.account.add")
        bridge.adapterList = [bridge.adapter("one")]
        bridge.event("adapters_changed")
        verify(!one("firstRun").visible)
        compare(one("emptyList").title, "No chats yet")
        bridge.adapterList[0].accounts[0].state = { type: "attention", value: "Logos Chat is not answering" }
        bridge.event("adapters_changed")
        compare(one("emptyList").title, "Your chats can't be shown now")
    }

    function test_a_silent_hub_is_waited_for() {
        const silent = createTemporaryObject(bridges, test, { failures: { conversations: "unavailable", adapters: "unavailable" } })
        app.destroy()
        app = createTemporaryObject(apps, test, { bridge: silent, width: test.width, height: test.height })
        compare(one("starting").title, "Starting…")
        app.late = true
        verify(one("tryAgain").visible)
        silent.failures = {}
        silent.adapterList = [silent.adapter("one")]
        mouseClick(one("tryAgain"))
        tryVerify(() => !one("starting").visible)
    }

    function test_troubles_at_the_foot() {
        const a = bridge.adapter("one"), b = bridge.adapter("two", "not_running")
        a.accounts[0].state = { type: "attention", value: "sign in" }
        bridge.adapterList = [a, b]
        bridge.event("adapters_changed")
        waitForRendering(app)
        compare(all("troubleText").map(t => t.text), ["P-one needs attention", "P-two isn't running"])
        mouseClick(all("trouble").find(t => t.modelData.module === "one"))
        compare(bridge.requests[0].params.app, "one_ui")
        bridge.adapterList = [a, b, bridge.adapter("three", "not_running")]
        bridge.event("adapters_changed")
        compare(all("troubleText").map(t => t.text), ["3 accounts need attention"])
        mouseClick(one("trouble"))
        verify(app.showSettings)
    }
}
