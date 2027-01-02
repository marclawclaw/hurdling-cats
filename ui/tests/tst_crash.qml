import QtQuick
import QtTest

import "../qml"

// In the Qt that Basecamp ships, 6.9.2, a plain object that gets keys added and deleted for long enough takes the whole
// process with it. Newer versions don't, so check.sh runs the tests with that one. A failure here is a crash, not a FAIL line.
TestCase {
    id: test
    name: "Crash"
    when: windowShown
    width: 1000
    height: 720
    visible: true

    property var bridge
    property var app
    property int seed
    property int made: 0

    Component { id: bridges; FakeBridge {} }
    Component { id: apps; Main {} }

    function init() {
        bridge = createTemporaryObject(bridges, test)
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.chatList = [bridge.chat("one", "dm"), bridge.group("one", "group"), bridge.chat("one", "empty"), bridge.chat("two", "other")]
        put("dm", bridge.message("d1", "Hey@ this is a DM", true))
        put("dm", bridge.message("d2", "Hi! Got your DM. This is long enough for two lines in a narrow window. Try a reply or a reaction next.", false))
        put("group", bridge.message("g1", "a first message in the new group", true))
        put("other", bridge.message("o1", "over here", false))
        app = createTemporaryObject(apps, test, { bridge: bridge, width: test.width, height: test.height })
        app.store.listPause = 0
        waitForRendering(app)
    }

    function rnd(n) {
        seed = (seed * 1103515245 + 12345) % 2147483648
        return Math.floor(seed / 65536) % n
    }

    function put(id, message) { bridge.history[id] = (bridge.history[id] || []).concat([message]) }

    // Each comes and goes in any order, which is what it takes.
    function churn(come, go) {
        const there = {}
        seed = 1
        for (let i = 0; i < 20000; ++i) {
            const k = "key " + rnd(12)
            if (there[k])
                go(k)
            else
                come(k)
            there[k] = !there[k]
        }
    }

    function test_refreshes() {
        const ends = new Map()
        churn(k => app.store.coalesce(k, done => ends.set(k, done)), k => ends.get(k)())
    }

    function test_drafts() {
        churn(k => app.store.setDraft(k, { text: k, replyTo: null }), k => app.store.setDraft(k, null))
    }

    function test_pictures() {
        churn(k => app.store.pictures.show({ id: k, place: bridge.chatList[0].place, key: k }), k => app.store.pictures.hide(k))
    }

    // All of it together, as it comes in use.
    function test_use_data() {
        return [1, 5].map(s => ({ tag: "seed " + s, seed: s, steps: 1500 }))
    }

    function test_use(data) {
        seed = data.seed
        const store = app.store
        for (let step = 0; step < data.steps; ++step) {
            const i = rnd(4), place = bridge.chatList[i].place, id = place.conversation, has = bridge.history[id] || []
            const tell = () => { bridge.event("changed", place); bridge.event("conversations_changed") }
            switch (rnd(15)) {
            case 0:
            case 1:
                store.open(place)
                break
            case 2:
                put(id, bridge.message("n" + (++made), "Hi, I'm here.", rnd(2) === 0))
                tell()
                break
            case 3:
                bridge.history[id] = has.map(m => rnd(2) ? m : Object.assign({}, m, { reactions: rnd(2) ? [{ emoji: "👍", count: 1, mine: true }] : [] }))
                tell()
                break
            case 4:
                put(id, Object.assign(bridge.message("e" + (++made), "", false), { body: { type: "notice", value: "Somebody joined" } }))
                tell()
                break
            case 5:
                bridge.olderAtStart[id] = ["start", "gone", "more"][rnd(3)]
                tell()
                break
            case 6:
                bridge.history[id] = rnd(3) ? has.slice(1) : []
                tell()
                break
            case 7:
                bridge.hold = !bridge.hold
                if (!bridge.hold)
                    bridge.release()
                break
            case 8:
                app.width = 700 + rnd(300)
                break
            case 9:
                put(id, bridge.picture("p" + (++made), 48, 32, null))
                tell()
                break
            case 10:
                store.setDraft(JSON.stringify(place), rnd(2) ? { text: "half a thought", replyTo: null } : null)
                break
            case 11:
                if (store.main.messages.length)
                    store.openThread(store.main.messages[rnd(store.main.messages.length)])
                break
            case 12:
                store.closePanel()
                break
            case 13:
                if (has.length)
                    store.act(place, { type: "edit", key: has[0].key, text: "better " + step }, "Couldn't edit")
                break
            case 14:
                bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two", rnd(2) ? "running" : "not_running")]
                bridge.event("adapters_changed")
                break
            }
            if (rnd(4) === 0)
                wait(rnd(12))
        }
    }
}
