import QtQuick
import QtTest

import "../qml"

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

    function one(name) {
        const found = all(name)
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
        const bodies = [{ type: "media", value: { kind: "image/png", name: "cat.png", media: "m" } },
                        { type: "deleted" }, { type: "locked" }, { type: "unsupported", value: "a poll" }]
        bridge.history = { x: bodies.map((b, i) => Object.assign(bridge.message("m" + i, "", false), { body: b })) }
        open(0)
        const notes = () => all("bodyNote").filter(t => t.visible).map(t => t.text)
        tryVerify(() => notes().length === 4)
        for (const word of ["cat.png", "deleted", "can't read", "a poll"])
            verify(notes().some(n => n.indexOf(word) >= 0), word)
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
        shows(["Chats", "Chat y"])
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
        verify(titles().indexOf("Earlier chats (1)") >= 0)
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
        shows(["Channels", "general", "nix", "lobby", "Spaces", "Space cats"])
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

    function sends() { return bridge.called("act").map(c => JSON.parse(c.args[1])).filter(a => a.type === "send") }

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
