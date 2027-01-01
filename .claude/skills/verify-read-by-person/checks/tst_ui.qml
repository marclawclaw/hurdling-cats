import QtQuick
import QtTest

import "../qml/HurdlingCats"

// The real Store and Timeline over FakeBridge, through every order of events up to a length: whether the UI calls
// something read only when the person had it in front of them for a second, or pressed "Mark as read".
// check.sh puts this beside a copy of the UI's tests, and fills in the four numbers.
TestCase {
    id: test
    name: "ReadByPerson"

    readonly property int length: 4 // LENGTH
    readonly property int worker: 0 // WORKER
    readonly property int workers: 1 // WORKERS
    // How long someone has to have a message in front of them, in ms.
    readonly property int longEnough: 1000

    readonly property var events: [
        "a message arrives",
        "you open the chat",
        "you open another chat",
        "you look at it for half a second",
        "you look at it for two seconds",
        "the app is out of sight for two seconds",
        "you scroll up",
        "you scroll down to the newest message",
        "you send a message",
        "you send a message, and another arrives before the hub answers",
        "you press \"Mark as read\"",
        "you press \"Mark as read\", and a message arrives before the hub answers",
        "you press \"Mark as unread\"",
        "you go to the last message but one, which a search found"
    ]

    property var bridge
    property var store
    property var breaks: []
    property int tried: 0
    property int reads: 0

    // Of the order under way.
    property var steps: []
    property real time: 0
    property int asked: 0
    // By key: how long it has been in front of the person without a break, and whether they pressed "Mark as read" on it.
    property var watched: ({})
    property var pressed: ({})
    property var read: ({})
    property bool markPressed: false
    property bool automatic: true

    Component { id: bridges; FakeBridge {} }
    Component { id: stores; Store { retryDelay: 20; launchWait: 100; showWait: 100; listPause: 0 } }

    function news() { return bridge.history.x.filter(m => !m.sender.me) }
    function open() { return store.selectedKey !== "" && store.main.place && store.main.place.conversation === "x" }

    function begin(auto) {
        bridge = createTemporaryObject(bridges, test)
        bridge.adapterList = [bridge.adapter("one"), bridge.adapter("two")]
        bridge.chatList = [bridge.chat("one", "x"), bridge.chat("two", "y")]
        bridge.fill("x", 1)
        bridge.fill("y", 1)
        store = createTemporaryObject(stores, test, { bridge: bridge })
        store.setUi({ markRead: auto })
        automatic = auto
        steps = []
        time = 10000
        asked = 0
        watched = {}
        pressed = {}
        read = {}
        markPressed = false
        count()
    }

    // The adapter's part: what is unread, by what it was told.
    function count() {
        const c = bridge.chatList[0].conversation
        c.unread = news().filter(m => !read[m.key]).length
        bridge.event("conversations_changed")
    }

    function arrive() {
        bridge.history.x = bridge.history.x.concat([bridge.message("m" + bridge.history.x.length, "hello", false)])
        const atEnd = open() && store.main.newestShown !== "" && !up
        bridge.event("changed", bridge.chatList[0].place)
        count()
        if (atEnd)
            show(false)
    }

    // What MessageList tells the timeline: the newest message on screen.
    property bool up: false
    // The first message on screen, where a search went past those before it. Else all before count as seen.
    property int from: 0
    function show(first) {
        up = first
        from = 0
        const all = store.main.messages
        store.main.newestShown = !open() || !all.length ? "" : all[first ? 0 : all.length - 1].key
    }

    function look(ms) {
        for (let past = 0; past <= ms; past += 250) {
            if (open()) {
                const to = store.main.indexOf(store.main.newestShown)
                store.main.messages.forEach((m, i) => {
                    if (i <= to && i >= from || watched[m.key] !== undefined)
                        watched[m.key] = watched[m.key] === undefined ? 0 : watched[m.key] + (past ? 250 : 0)
                })
            }
            store.seen(time)
            judge()
            time += past < ms ? 250 : 0
        }
        // The next look starts a moment later.
        time += 1
    }

    function press() {
        news().forEach(m => pressed[m.key] = true)
        markPressed = true
        store.markRead(bridge.chatList[0])
    }

    function happens(event) {
        steps.push(events[event])
        switch (event) {
        case 0: arrive(); break
        case 1:
        case 2:
            // Leaving the chat, or opening it again, starts the time over.
            if (event === 2 && !open())
                return false
            if (event === 2 || !open())
                watched = {}
            store.open(bridge.chatList[event - 1].place)
            show(false)
            break
        case 3:
        case 4:
            if (!open())
                return false
            look(event === 3 ? 500 : 2000)
            break
        case 5:
            watched = {}
            for (let i = 0; i < 8; ++i)
                store.unseen()
            time += 2000
            break
        case 6:
        case 7:
            if (!open())
                return false
            show(event === 6)
            break
        case 8:
        case 9:
            if (!open())
                return false
            bridge.hold = event === 9
            store.send(store.main, "hi", null)
            if (event === 9) {
                bridge.history.x = bridge.history.x.concat([bridge.message("m" + bridge.history.x.length, "hello", false)])
                for (let i = 0; i < 5 && bridge.held.length; ++i)
                    bridge.release()
                bridge.hold = false
                bridge.release()
                bridge.event("changed", bridge.chatList[0].place)
                count()
            }
            show(false)
            break
        case 10: press(); break
        case 11:
            bridge.hold = true
            press()
            bridge.history.x = bridge.history.x.concat([bridge.message("m" + bridge.history.x.length, "hello", false)])
            bridge.hold = false
            bridge.release()
            bridge.event("changed", bridge.chatList[0].place)
            break
        case 12: store.markUnread(bridge.chatList[0]); break
        case 13: {
            const at = bridge.history.x.length - 2
            if (at < 0)
                return false
            watched = {}
            store.goTo(bridge.chatList[0].place, bridge.history.x[at].key)
            wait(0)
            show(true)
            store.main.newestShown = bridge.history.x[at].key
            from = at
            break
        }
        }
        return true
    }

    // Whether all of `few` happen in `many`, in that order.
    function within(few, many) {
        let at = 0
        many.forEach(m => at += at < few.length && m === few[at] ? 1 : 0)
        return at === few.length
    }

    // Keeps the orders that hold no shorter one with the same end, as judge.rs does.
    function note(what, mark) {
        const cause = "ui" + (automatic ? "" : ", with reading left to the button") + (mark ? ", unread mark" : "")
        const same = b => b.cause === cause && b.steps[b.steps.length - 1] === steps[steps.length - 1]
        if (breaks.some(b => same(b) && within(b.steps, steps)))
            return
        breaks = breaks.filter(b => !(same(b) && within(steps, b.steps)))
        breaks.push({ cause: cause, steps: steps.slice(), what: what })
    }

    // Looks at what the UI asked for since the last time.
    function judge() {
        const all = bridge.called("act")
        const seen = k => automatic && watched[k] >= longEnough
        for (; asked < all.length; ++asked) {
            const place = JSON.parse(all[asked].args[0]), action = JSON.parse(all[asked].args[1])
            const c = bridge.chatList[0].conversation
            if (action.type === "mark_unread") {
                if (!action.on && c.marked_unread && !markPressed && !news().some(m => seen(m.key)))
                    note("the UI takes the unread mark away", true)
                c.marked_unread = action.on
                markPressed = false
            } else if (action.type === "mark_read" && place.conversation === "x") {
                const to = bridge.history.x.findIndex(m => m.key === action.key)
                const now = bridge.history.x.slice(0, to + 1).filter(m => !m.sender.me && !read[m.key])
                const wrong = now.filter(m => !seen(m.key) && !pressed[m.key]).map(m => m.key)
                if (wrong.length)
                    note(wrong.join(", ") + " not read by the person, but the UI says that the chat is read up to " + action.key)
                now.forEach(m => read[m.key] = true)
                reads += now.length - wrong.length
                c.marked_unread = false
                markPressed = false
            } else if (action.type === "mark_read") {
                note("the UI calls another chat read")
            }
        }
    }

    function test_read_only_by_the_person() {
        const orders = Math.pow(events.length, length)
        for (const auto of [true, false]) {
            for (let n = worker; n < orders; n += workers) {
                begin(auto)
                let all = true
                for (let at = 0, rest = n; at < length && all; ++at, rest = Math.floor(rest / events.length)) {
                    all = happens(rest % events.length)
                    if (all) {
                        judge()
                        count()
                    }
                }
                tried += all ? 1 : 0
                store.destroy()
                bridge.destroy()
                if (n % 50 === worker % 50)
                    wait(0)
            }
        }
        for (const b of breaks)
            console.log("\nBREAK\t" + b.cause + ": " + b.steps.join("|") + "\t" + b.what)
        console.log("\nTRIED\tui\t" + tried + "\t-\t" + reads)
    }
}
