import QtQuick

import "logic.js" as Logic

// The messages of one place, a chat or a thread, as far back as they were loaded, and what was read.
Item {
    id: root

    required property var store
    property var place: null
    readonly property string key: place ? Logic.key(place) : ""
    // What the adapter counts here, kept current by the store.
    property int unread: 0
    property bool markedUnread: false

    // Oldest first, as the adapter gives them.
    property var messages: []
    // The rows that show them, newest first, as {key, json}: see Logic.arrange.
    readonly property ListModel rows: ListModel {}
    // The names senders chose, by address, for quotes.
    property var senders: ({})
    property string older: ""
    property bool loaded: false
    property bool loadingOlder: false
    property string error: ""

    // The first message that was new when the place was opened. It stays until the place is left.
    property string newFrom: ""
    // How many were new then, while the first of them is further back than what is loaded.
    property int farNew: 0
    property bool seeking: false
    // Marked unread by the person while open: nothing is read until it is opened again.
    property bool paused: false

    // The view says which message is the newest on screen, "" while it shows none.
    property string newestShown: ""
    // The newest message that has been on screen, and how many from others came after it.
    property string newestSeen: ""
    property int newBelow: 0

    property int _generation: 0
    property int _unreadThen: 0
    property string _newestThen: ""
    property string _readTo: ""
    property string _sample: ""

    readonly property var pending: store.outbox[key] || []

    // The first messages of a place just opened are there.
    signal opened()
    signal firstNewFound()
    signal sending()

    function open(at, unreadNow) {
        _generation++
        seekAgain.stop()
        place = at
        messages = []
        rows.clear()
        senders = {}
        older = ""
        loaded = false
        loadingOlder = false
        error = ""
        newFrom = ""
        farNew = 0
        seeking = false
        paused = false
        newestShown = ""
        newestSeen = ""
        newBelow = 0
        _unreadThen = unreadNow || 0
        _readTo = ""
        _sample = ""
        refresh()
    }

    function indexOf(k) {
        return k === "" ? -1 : messages.findIndex(function (m) { return m.key === k })
    }

    function _window(before, limit, done) {
        store.call("window", [JSON.stringify(place), before, limit], done)
    }

    function _job() {
        return "window:" + root + _generation
    }

    // Reads again everything that was on screen, which edits and reactions may have changed.
    function refresh() {
        if (!place)
            return
        var generation = _generation
        store.coalesce(_job(), function (done) {
            if (generation !== _generation) {
                done()
                return
            }
            var wanted = Math.max(store.pageSize, messages.length, loaded ? 0 : Math.min(200, _unreadThen + 10))
            var oldest = messages.length ? messages[0].key : ""
            var page = function (before, newer, readTo) {
                var limit = Math.min(200, before === "" ? wanted : wanted - newer.length + store.pageSize)
                _window(before, Math.max(1, limit), function (r) {
                    if (generation !== _generation) {
                        done()
                    } else if (r.ok === undefined) {
                        if (before !== "" && r.error.code === "not_found")
                            _apply(newer, "more", readTo)
                        else
                            error = r.error.message
                        done()
                    } else {
                        var all = r.ok.messages.concat(newer)
                        readTo = readTo || r.ok.read_to || ""
                        var at = all.findIndex(function (m) { return m.key === oldest })
                        if (oldest === "" || at >= 0 || r.ok.older !== "more" || r.ok.messages.length === 0
                                || all.length >= wanted + 200) {
                            // No further back than what was loaded before.
                            _apply(at > 0 ? all.slice(at) : all, at > 0 ? "more" : r.ok.older, readTo)
                            done()
                        } else {
                            page(r.ok.messages[0].key, all, readTo)
                        }
                    }
                })
            }
            page("", [], "")
        })
    }

    // `list` is oldest first.
    function _apply(list, olderThan, readTo) {
        var first = !loaded
        messages = list
        older = olderThan
        error = ""
        _readTo = readTo
        if (first)
            _newestThen = list.length ? list[list.length - 1].key : ""
        else if (farNew)
            _findFirst("")
        if (first && _unreadThen > 0) {
            if (readTo !== "" || olderThan !== "more")
                newFrom = Logic.firstNew(list, readTo)
            else
                farNew = _unreadThen
        }
        loaded = true
        arrange()
        _count()
        store.dropSent(key, list)
        if (first)
            opened()
    }

    // Looks for the first new message in what is loaded, by where reading stopped or else by how many were
    // new: the newest ones may have been read since.
    function _findFirst(readTo) {
        var others = messages.slice(0, indexOf(_newestThen) + 1).filter(function (m) { return !m.sender.me })
        if (readTo === "" && others.length >= farNew)
            newFrom = others[others.length - farNew].key
        else if (readTo !== "" || older !== "more")
            newFrom = Logic.firstNew(messages, readTo)
        else
            return
        farNew = 0
    }

    function arrange() {
        var chosen = Object.create(null)
        messages.forEach(function (m) { if (m.sender.name) chosen[m.sender.address] = m.sender.name })
        senders = chosen
        Logic.sync(rows, Logic.arrange(messages, { now: store.now, newFrom: newFrom }).reverse(),
                   function (r) { return r.key })
    }

    function loadOlder(count, then) {
        if (!place || older !== "more" || !messages.length || store.isBusy(_job()))
            return
        var generation = _generation
        loadingOlder = true
        store.coalesce(_job(), function (done) {
            _window(messages[0].key, count || store.pageSize, function (r) {
                if (generation !== _generation) {
                    done()
                    return
                }
                loadingOlder = false
                var startOver = r.ok === undefined && r.error.code === "not_found"
                if (r.ok !== undefined) {
                    messages = r.ok.messages.concat(messages)
                    older = !r.ok.messages.length && r.ok.older === "more" ? "start" : r.ok.older
                    error = ""
                    if (farNew)
                        _findFirst(r.ok.read_to || "")
                    arrange()
                } else if (startOver) {
                    // The adapter started over and the keys are new ones.
                    messages = []
                    rows.clear()
                } else {
                    error = r.error.message
                }
                done()
                if (startOver)
                    refresh()
                if (then)
                    then(r.ok !== undefined)
            })
        })
    }

    // Loads back to the first new message.
    function goToFirst() {
        seeking = farNew > 0
        if (!seeking)
            return firstNewFound()
        if (store.isBusy(_job()))
            return seekAgain.restart()
        var generation = _generation
        loadOlder(200, function (ok) {
            if (generation !== _generation)
                return
            if (ok && farNew) {
                goToFirst()
                return
            }
            seeking = false
            if (ok)
                firstNewFound()
        })
    }

    Timer {
        id: seekAgain
        interval: 200
        onTriggered: root.goToFirst()
    }

    onNewestShownChanged: _count()

    function _count() {
        var shown = indexOf(newestShown), seen = indexOf(newestSeen)
        if (shown > seen) {
            newestSeen = newestShown
            seen = shown
        }
        newBelow = seen < 0 ? 0 : messages.slice(seen + 1).filter(function (m) { return !m.sender.me }).length
    }

    // Asked every second that the person can see the app. What was on screen the last time too, was read.
    function seen() {
        var was = _sample
        _sample = newestShown
        if (!store.ui.markRead || paused || was === "" || newestShown === "")
            return
        markRead(Math.min(indexOf(was), indexOf(newestShown)))
    }

    function unseen() {
        _sample = ""
    }

    function markRead(at) {
        if (at < 0 || !unread && !markedUnread || !markedUnread && at <= indexOf(_readTo))
            return
        store.markReadTo(place, messages[at].key, function (last) { return indexOf(last) >= at })
    }
}
