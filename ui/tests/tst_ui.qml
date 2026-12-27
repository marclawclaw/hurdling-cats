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

    function one(name) {
        const found = all(name)
        verify(found.length > 0, name)
        return found[0]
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
        tryVerify(() => all("reply", row)[0].visible)
        for (const name of ["react", "edit", "delete"])
            verify(!all(name, row)[0].visible, name)
    }

    function test_every_kind_of_body_says_something() {
        const bodies = [{ type: "media", value: { kind: "image/png", name: "cat.png", media: "m" } },
                        { type: "deleted" }, { type: "locked" }, { type: "unsupported", value: "a poll" }]
        bridge.history = { x: bodies.map((b, i) => Object.assign(bridge.message("m" + i, "", false), { body: b })) }
        open(0)
        const notes = () => all("bodyNote").filter(t => t.visible).map(t => t.text)
        tryVerify(() => notes().length === 4)
        for (const word of ["cat.png", "deleted", "cannot read", "a poll"])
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
        app.store.query = "chat y"
        waitForRendering(app)
        compare(app.store.chats.count, 1)
    }

    function test_a_narrow_window_shows_one_pane() {
        app.width = 420
        waitForRendering(app)
        verify(one("chatList").visible)
        verify(!one("messageList").visible)
        open(0)
        verify(!one("chatList").visible)
        verify(one("messageList").visible)
        mouseClick(one("backButton"))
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
        compare(app.store.messages.count, 51)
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
        compare(app.store.messages.count, 50)
        const list = one("messageList")
        verify(app.store.atBottom)
        tryVerify(() => {
            mouseWheel(list, list.width / 2, list.height / 2, 0, 1200)
            return app.store.messages.count === 130
        }, 10000)
        verify(!app.store.atBottom)
        verify(one("olderText").text.indexOf("Start") >= 0)
    }
}
