import QtQuick

import "logic.js" as Logic

// Finds messages by their words: reads the newest ones of one chat after the other, as an open chat would, and marks
// nothing as read. What was read stays in memory until the search is cleared, so that another letter reads nothing again.
Item {
    id: root

    required property var store
    // The most chats, messages of each, and messages asked for at a time.
    readonly property int most: 50
    readonly property int depth: 500
    readonly property int pageSize: 200
    // How long typing has to rest.
    property int delay: 400
    // How long to wait for messages that are still loading, and how often without any coming.
    property int retryDelay: 250
    readonly property int retries: 8

    // "idle", "searching" or "done".
    property string phase: "idle"
    property var words: []
    // By chat, as they were searched: {chat, messages: [{key, sender, timestamp_ms, text, file}]}, newest first.
    property var found: []
    // Chats gone through, out of how many; those that couldn't be read, and those that could only in part.
    property int searched: 0
    property int of: 0
    property int failed: 0
    property int partly: 0
    // The chats of which all found messages are listed.
    property var open: ({})

    // Says so at most this often while it goes on.
    property int tellPause: 250
    signal changed()

    property var _queue: []
    // What was read, by Logic.key(place).
    property var _held: ({})
    // A call is under way, which may be for a search that was dropped since.
    property bool _calling: false

    function look(text) {
        var next = Logic.words(text)
        if (next.join(" ") === words.join(" "))
            return
        begin.stop()
        again.stop()
        tell.stop()
        words = next
        found = []
        searched = of = failed = partly = 0
        open = {}
        _queue = []
        if (!next.length)
            _held = {}
        phase = next.join(" ").length < 2 ? "idle" : "searching"
        if (phase === "searching")
            begin.restart()
    }

    function toggle(chat) {
        var now = Object.assign({}, open)
        now[chat] = !now[chat]
        open = now
        changed()
    }

    Timer {
        id: begin
        interval: root.delay
        onTriggered: {
            root._queue = root.store.conversations.filter(function (l) {
                return !Logic.isInvited(l) && !Logic.isJoinable(l)
            }).sort(Logic.newestFirst).slice(0, root.most)
            root.of = root._queue.length
            root._step()
        }
    }

    Timer {
        id: again
        onTriggered: root._step()
    }

    Timer {
        id: tell
        interval: root.tellPause
        onTriggered: root.changed()
    }

    // What is held of a chat, or an empty start of it. One that got a message since is read again.
    function _hold(listed) {
        var k = Logic.key(listed.place)
        var h = _held[k]
        if (!h || h.activity !== listed.conversation.activity_ms)
            h = _held[k] = { chat: k, place: listed.place, activity: listed.conversation.activity_ms, messages: [], before: "",
                             count: 0, tries: 0, read: false, broken: false }
        return h
    }

    // Goes through the chats that are held, until one has to be read or the app has waited long enough.
    function _step() {
        if (phase !== "searching" || _calling || begin.running)
            return
        for (var since = Date.now(); searched < of; ++searched) {
            var h = _hold(_queue[searched])
            if (!h.read)
                return _read(h)
            if (Date.now() - since > 10)
                return _rest(0)
            _match(h)
        }
        tell.stop()
        phase = "done"
        changed()
    }

    function _rest(ms) {
        again.interval = ms
        again.restart()
        if (!tell.running)
            tell.start()
    }

    function _match(h) {
        var hits = h.messages.filter(function (m) { return words.every(function (w) { return m.folded.indexOf(w) >= 0 }) })
        if (hits.length)
            found = found.concat([{ chat: h.chat, messages: hits.map(function (m) { return Object.assign({}, m) }) }])
        if (h.broken && h.count)
            partly++
        else if (h.broken)
            failed++
    }

    function _read(h) {
        _calling = true
        store.call("window", [JSON.stringify(h.place), h.before, Math.min(pageSize, depth - h.count)], function (r) {
            _calling = false
            // Another search may wait by now, and can use this too.
            _rest(_take(h, r) ? 0 : retryDelay)
        })
    }

    // Answers whether to go on at once.
    function _take(h, r) {
        if (r.ok === undefined) {
            // Older messages are on their way to the adapter.
            if (r.error.code === "unavailable" && ++h.tries < retries)
                return false
            h.read = h.broken = true
            return true
        }
        h.tries = 0
        h.count += r.ok.messages.length
        r.ok.messages.slice().reverse().forEach(function (m) {
            var text = Logic.searchable(m.body)
            if (text !== "")
                h.messages.push({ key: m.key, sender: m.sender, timestamp_ms: m.timestamp_ms, text: text, folded: Logic.fold(text),
                                  file: m.body.type === "media" })
        })
        if (!r.ok.messages.length || r.ok.older !== "more" || h.count >= depth)
            h.read = true
        else
            h.before = r.ok.messages[0].key
        return true
    }
}
