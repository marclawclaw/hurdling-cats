import QtQuick
import QtTest

import "../qml"

// 500 conversations and 300 channels must not make the app stall. The limits are far above what it
// takes here (see the printed numbers), to only catch what grows with the square of the list.
// A busy machine can hold up any one step, so a step is too slow if it is so in each of three tries.
TestCase {
    id: test
    name: "Many"
    when: windowShown
    width: 1100
    height: 720
    visible: true

    property var bridge
    property var app
    property var slow: []

    Component { id: bridges; FakeBridge {} }
    Component { id: apps; Main {} }

    function init() {
        bridge = createTemporaryObject(bridges, test)
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        const list = []
        for (let i = 0; i < 500; ++i) {
            const c = bridge.chat(i % 2 ? "one" : "two", "c" + i, i % 7 ? 0 : 3)
            Object.assign(c.conversation, { peer: "@person" + i + ":example.org", activity_ms: 1e12 + i * 1e6, preview: "words ".repeat(12) })
            list.push(c)
        }
        const sections = {}
        for (let i = 0; i < 300; ++i) {
            const c = bridge.chat("one", "ch" + i)
            Object.assign(c.conversation, { kind: "channel", unread: i % 3, activity_ms: 1e12 + i })
            list.push(c)
            const s = "s" + Math.floor(i / 60)
            sections[s] = (sections[s] || []).concat(["ch" + i])
        }
        bridge.chatList = list
        bridge.spaceList = [bridge.space("one", "big", sections)]
        bridge.fill("c1", 200)
        for (let i = 450; i < 500; ++i)
            bridge.fill("c" + i, 500)
    }

    function took(what, limit, job) {
        const start = Date.now()
        job()
        const ms = Date.now() - start
        console.info(what + ": " + ms + " ms")
        if (ms >= limit)
            slow.push(what + ": " + ms + " ms")
    }

    function test_many() {
        const tries = []
        do {
            if (tries.length)
                init()
            slow = []
            use()
            if (app)
                app.destroy()
            tries.push(slow)
        } while (slow.length && tries.length < 3)
        const always = slow.map(s => s.split(":")[0]).filter(what => tries.every(t => t.some(s => s.split(":")[0] === what)))
        compare(always.join(", "), "", "too slow in all of " + tries.length + " tries")
    }

    function use() {
        took("open the app", 3000, () => {
            app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
            waitForRendering(app)
        })
        app.store.listPause = 0
        compare(app.store.rows.count, 500)
        const search = findChild(app, "search")
        for (const text of ["p", "pe", "per", "person4", ""])
            took("search for \"" + text + "\"", 500, () => search.text = text)
        // Every message of 25,000.
        search.text = "text"
        tryCompare(app.store.search, "phase", "done", 20000)
        compare(app.store.search.found.length, 50)
        app.store.search.delay = 0
        took("one more letter for the messages", 1000, () => {
            search.text = "text 4"
            tryCompare(app.store.search, "phase", "done", 20000)
        })
        took("list all found in a chat", 500, () => app.store.search.toggle(app.store.search.found[0].chat))
        search.text = ""
        took("an event that moves a chat to the top", 500, () => {
            bridge.chatList[3].conversation.activity_ms = 2e12
            bridge.event("conversations_changed")
        })
        compare(JSON.parse(app.store.rows.get(0).json).title, "Chat c3")
        took("open a chat", 500, () => {
            app.store.open(bridge.chatList[1].place)
            waitForRendering(app)
        })
        took("a message in it", 500, () => {
            bridge.history.c1.push(bridge.message("new", "hello", false))
            bridge.event("changed", bridge.chatList[1].place)
            bridge.event("conversations_changed")
        })
        took("to the spaces", 500, () => app.store.setUi({ tab: "spaces" }))
        took("open a space of 300 channels", 500, () => app.store.toggleUi("open", '["one","a","big"]'))
        compare(app.store.rows.count, 306)
        took("and back", 500, () => app.store.setUi({ tab: "chats" }))
    }
}
