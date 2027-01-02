import QtCore
import QtQuick

import "logic.js" as Logic

// All the app's state and every call it makes. The views only read it and call its functions.
Item {
    id: store

    // Basecamp's `logos`, or a stand-in for it in tests.
    property var bridge: null

    readonly property string selfApp: "hurdling_cats_ui"
    readonly property int pageSize: 50
    property int retryDelay: 2000
    property int launchWait: 12000
    property int showWait: 4000
    // How long an account has to be gone before what was written in its chats is forgotten.
    property int forgetAfter: 10000
    // The list is read at most this often, however many events arrive.
    property int listPause: 300
    // Whether this app is the one Basecamp shows. The view keeps it current.
    property bool shown: true
    // Whether the person has it in front of them: it is shown, and has the keyboard.
    property bool watched: false
    // For "Today" and the times in the list. Moves when the day does.
    property double now: Date.now()

    property bool loaded: false
    property bool adaptersLoaded: false
    property var adapters: []
    readonly property var protocols: Logic.protocols(adapters, loadedPictures.icon)
    property var conversations: []
    property var spaces: []
    property var names: ({})
    // Whose address was compared with them: see Logic.verified.
    property var verified: ({})
    // All of the above as Logic.index makes it.
    property var index: Logic.index({ adapters: [], conversations: [], spaces: [], names: {}, previews: true, now: 0 })
    readonly property var tabCounts: Logic.tabCounts(index)

    // The rows of the list: see Logic.chatRows, spaceRows and searchRows.
    readonly property ListModel rows: ListModel {}
    property string query: ""
    readonly property alias search: messageSearch
    property var filter: ({ unread: false, account: "" })
    // Lists opened for now: "earlier", and spaces whose channels to join are shown.
    property var expanded: ({})

    // Kept by the hub.
    property var ui: ({ open: {}, closed: {}, tab: "chats", from: "", sendWith: "enter", markRead: true, previews: true, alerts: "name" })
    property bool _uiLoaded: false

    // The open chat, as a place, or null.
    property var selected: null
    readonly property string selectedKey: selected ? Logic.key(selected) : ""
    readonly property var current: index.byKey[selectedKey] || null
    // The open chat as last listed: an adapter that stops takes its chats off the list, and what is on
    // screen keeps its name and who can read it.
    property var titled: null
    readonly property alias main: mainTimeline
    // What is beside the chat: "", "details", "threads" or "thread".
    property string panel: ""
    readonly property alias thread: threadTimeline
    // The message that the open thread hangs from.
    property var threadParent: null
    property var threads: []
    property var members: []

    // By Logic.key(place). These two survive quitting. Drafts change through setDraft() only.
    property var drafts: new Map()
    property var outbox: ({})
    readonly property alias pictures: loadedPictures
    readonly property alias sounds: allSounds
    readonly property alias alerts: desktopAlerts
    // The message whose picture is shown large, as {place, message}, or null.
    property var viewing: null
    // Where the key is that they are encrypted with: "keyring" or "file". "opening" until the hub has read what was
    // kept, and "" if nothing can be. Then, and when saving fails, `keptWhy` says why.
    property string keptIn: "opening"
    property string keptWhy: ""
    // Edits that were not saved, by [Logic.key(place), message key].
    property var edits: new Map()

    // The adapter waiting for the person's yes or no, or a refusal to show.
    property var confirm: null
    property bool registering: false

    property var reconnect: null
    property var notReconnected: []

    // Something to tell the person that needs no answer.
    signal noticed(string text)
    // The composer of the open chat should have the keyboard.
    signal writing()
    // The chats should be in front, not the settings.
    signal called()
    // The drafts from before quitting are there.
    signal draftsLoaded()
    // Somebody's link was opened, as Logic.asked has it.
    signal linkOpened(var link)

    // What gets entries added and taken away for as long as the app runs is a Map: in Basecamp's Qt, 6.9.2, a plain
    // object crashes after some hundred rounds of that. A copy that is made for each change is safe too.

    property int _generation: 0
    // Counts what was last asked to be in the panel.
    property int _panelAsked: 0
    property var _busy: new Map()
    // Accounts that are gone with Basecamp, as starts of their keys. Nothing of them is written down.
    property var _temporary: ({})
    property var _read: new Map()
    property int _requests: 0
    // What the hub has, and who waits for it to have what there is now.
    property string _kept: ""
    property var _keeping: []
    property double _seen: 0
    property double _sampled: 0
    // A new chat to name once the hub lists it: {key, name}.
    property var _toName: null

    Timeline {
        id: mainTimeline
        store: store
        unread: store.current ? store.current.conversation.unread : 0
        markedUnread: !!store.current && store.current.conversation.marked_unread
        // Reading the same message once more is what takes the mark away.
        onMarkedUnreadChanged: if (markedUnread && store.selected) store._read.delete(Logic.key(store.selected))
    }

    Timeline {
        id: threadTimeline
        store: store
        unread: store.threadParent && store.threadParent.thread ? store.threadParent.thread.unread : 0
    }

    Pictures { id: loadedPictures; store: store }
    Sounds { id: allSounds; store: store }
    Alerts { id: desktopAlerts; store: store }
    MessageSearch {
        id: messageSearch
        store: store
        onChanged: store.showRows()
    }

    // --- calls ---

    // The app's own backend, which passes on what we ask of the hub, and has the links that Basecamp was given.
    property var backend: null
    property int _asked: 0
    // By the number of the call, what waits for its reply.
    property var _waiting: new Map()

    function call(method, args, done, timeout) {
        if (!backend)
            return done(Logic.failure("unavailable", "Hurdling Cats isn't running"))
        var id = ++_asked
        _waiting.set(id, done)
        backend.ask(id, method, JSON.stringify(args), timeout || 15000)
    }

    function _answered(id, reply) {
        var done = _waiting.get(id)
        _waiting.delete(id)
        if (done)
            done(Logic.reply(reply))
    }

    function _start() {
        if (backend || !bridge || !bridge.isViewModuleReady(selfApp))
            return
        backend = bridge.module(selfApp)
        alerts.start()
        refreshAll()
        _loadKept()
        _takeLink()
    }

    Connections {
        target: store.backend

        function onAnswered(id, reply) { store._answered(id, reply) }
        function onLinkChanged() { store._takeLink() }

        function onHappened(event, place) {
            if (event === "adapters_changed")
                store.refreshAll()
            else if (event === "conversations_changed")
                store.refreshConversations()
            else if (event === "changed")
                store.refreshPlace(JSON.parse(place))
            else if (event === "notification_clicked")
                store.alerts.clicked(place)
        }
    }

    // Calls that wait for a protocol's network.
    function callSlow(method, args, done) {
        call(method, args, done, 65000)
    }

    // One run of `job` at a time. Asking while it runs makes it run once more afterwards.
    function coalesce(name, job) {
        if (_busy.has(name)) {
            _busy.set(name, job)
            return
        }
        _busy.set(name, null)
        job(function () {
            var again = _busy.get(name)
            _busy.delete(name)
            if (again)
                coalesce(name, again)
        })
    }

    function isBusy(name) {
        return _busy.has(name)
    }

    function refreshAll() {
        refreshAdapters()
        refreshConversations()
        refreshOpen()
    }

    function refreshAdapters() {
        coalesce("adapters", function (done) {
            call("adapters", [], function (r) {
                if (r.ok !== undefined)
                    _setAdapters(r.ok)
                else
                    retryLoad.restart()
                done()
            })
        })
    }

    function _setAdapters(list) {
        list.forEach(function (a) {
            a.accounts.forEach(function (x) {
                if (x.temporary)
                    _temporary[JSON.stringify([a.module, x.id]).slice(0, -1) + ","] = true
            })
        })
        // Signed out or unlinked: its chats are gone. An adapter that isn't running, or has just started, may only
        // not know the account yet.
        var gone = []
        adapters.forEach(function (before) {
            var now = list.find(function (a) { return a.module === before.module })
            if (before.state !== "running" || !now || now.state !== "running")
                return
            before.accounts.forEach(function (b) {
                if (!now.accounts.some(function (a) { return a.id === b.id }))
                    gone.push(JSON.stringify([before.module, b.id]).slice(0, -1) + ",")
            })
        })
        adapters = list
        adaptersLoaded = true
        gone.forEach(function (start) {
            if (selectedKey.indexOf(start) === 0)
                open(null)
            alerts.forget(start)
        })
        if (gone.length) {
            forgetGone.accounts = forgetGone.accounts.concat(gone)
            forgetGone.restart()
        }
        _reindex()
        _stepReconnect()
    }

    function adapter(module) {
        return adapters.find(function (a) { return a.module === module }) || null
    }

    function account(place) {
        var a = place ? adapter(place.module) : null
        return a ? a.accounts.find(function (x) { return x.id === place.account }) || null : null
    }

    // Names what the account now remembers of what it was told: see `Account::run`. Empty while it isn't there.
    function runOf(place) {
        var a = account(place)
        return a ? a.run : ""
    }

    function refreshConversations() {
        if (listPause > 0 && listTimer.running) {
            listTimer.again = true
            return
        }
        if (listPause > 0)
            listTimer.restart()
        coalesce("list", function (done) {
            var left = 3
            var got = {}
            var take = function (what) {
                return function (r) {
                    got[what] = r.ok
                    if (--left)
                        return
                    if (got.conversations !== undefined) {
                        conversations = got.conversations
                        loaded = true
                    }
                    if (!got.conversations || !got.spaces || !got.people)
                        retryLoad.restart()
                    if (got.spaces)
                        spaces = got.spaces
                    if (got.people) {
                        names = Logic.names(got.people)
                        verified = Logic.verified(got.people)
                    }
                    _reindex()
                    if (got.conversations)
                        alerts.look()
                    _nameNew()
                    Object.keys(_changes).forEach(function (k) { _settle(k, ["rename", "set_inviters", "set_disappearing"]) })
                    done()
                }
            }
            ;["conversations", "spaces", "people"].forEach(function (what) { call(what, [], take(what)) })
        })
        if (!_uiLoaded)
            _loadUi()
    }

    Timer {
        id: listTimer
        property bool again: false
        interval: store.listPause
        onTriggered: {
            if (again) {
                again = false
                store.refreshConversations()
            }
        }
    }

    function _reindex() {
        index = Logic.index({ adapters: adapters, conversations: conversations, spaces: spaces, names: names,
                              verified: verified, previews: ui.previews, now: now })
        if (current)
            titled = current
        showRows()
    }

    // Makes the list's rows again, which most changes to this app's own state need.
    function showRows() {
        var failed = {}
        Object.keys(outbox).forEach(function (k) {
            outbox[k].forEach(function (e) { if (e.state === "failed") failed[e.chat] = true })
        })
        var o = { selected: selectedKey, drafts: drafts, failed: failed, filter: filter, open: ui.open, closed: ui.closed,
                  expanded: expanded }
        var made = query.trim() !== "" ? Logic.searchRows(index, o, query, messageSearch)
                 : ui.tab === "spaces" ? Logic.spaceRows(index, o) : Logic.chatRows(index, o)
        Logic.sync(rows, made, function (r) { return r.key })
    }

    onQueryChanged: {
        messageSearch.look(query)
        showRows()
    }
    onFilterChanged: showRows()
    onExpandedChanged: showRows()

    function toggleExpanded(what) {
        var next = Object.assign({}, expanded)
        next[what] = !next[what]
        expanded = next
    }

    // --- what the hub keeps for this app ---

    function _loadUi() {
        coalesce("ui", function (done) {
            call("ui_state", [], function (r) {
                if (r.ok !== undefined && !_uiLoaded) {
                    _uiLoaded = true
                    try {
                        var kept = JSON.parse(r.ok)
                        if (kept && typeof kept === "object")
                            ui = Object.assign({}, ui, kept)
                    } catch (e) {
                        // Nothing kept yet.
                    }
                    _reindex()
                }
                done()
            })
        })
    }

    function setUi(change) {
        ui = Object.assign({}, ui, change)
        if (change.previews !== undefined)
            _reindex()
        else
            showRows()
        // Saving before it was read would undo what was kept.
        if (_uiLoaded)
            saveUi.restart()
    }

    // `what` is "open" for spaces and "closed" for sections.
    function toggleUi(what, k) {
        var map = Object.assign({}, ui[what])
        if (map[k])
            delete map[k]
        else
            map[k] = true
        var change = {}
        change[what] = map
        setUi(change)
    }

    Timer {
        id: markTimer
        property var waiting: []
        interval: store.retryDelay / 4
        onTriggered: {
            var all = waiting
            waiting = []
            all.forEach(w => store.markRead(w.listed, w.tries))
        }
    }

    Timer {
        id: saveUi
        interval: 500
        onTriggered: {
            var from = store._temporary[store.ui.from.slice(0, -1) + ","] ? "" : store.ui.from
            store.call("set_ui_state", [JSON.stringify(Object.assign({}, store.ui, { from: from }))], function () {})
        }
    }

    // --- what survives quitting ---

    function _loadKept() {
        call("kept", [], function (r) {
            if (r.ok === undefined) {
                // The system keyring may be asking for its password.
                if (r.error.code === "unavailable")
                    return retryKept.restart()
                keptIn = ""
                keptWhy = Logic.clean(r.error.message)
                return
            }
            _kept = r.ok.text
            var was = Logic.fromKept(_kept)
            // What was typed meanwhile wins.
            drafts = new Map(Object.entries(was.drafts).concat(Array.from(drafts)))
            // The last first, as each goes before what is there.
            was.outbox.reverse().forEach(function (e) {
                var k = Logic.key(e.place)
                // Never sent by itself: no run has the name null, so `mayDuplicate` holds.
                outbox[k] = [Object.assign(e, { state: "failed", attempts: 0, due: 0, key: null, run: null,
                                                note: e.note || "Closed while sending. It may or may not have been sent." })]
                        .concat(outbox[k] || [])
            })
            keptIn = r.ok.key_in
            _outboxTouched()
            showRows()
            draftsLoaded()
            keep()
        })
    }

    // Writes down what isn't sent, then goes on with `then`, whether that worked or not. Before loading it does not
    // write, as that would undo what was kept.
    function keep(then) {
        saveDrafts.stop()
        if (then)
            _keeping.push(then)
        var goOn = function () {
            var waiting = _keeping
            _keeping = []
            return function () { waiting.forEach(function (f) { f() }) }
        }
        if (keptIn === "opening" || keptIn === "")
            return goOn()()
        coalesce("keep", function (done) {
            var end = goOn()
            var made = Logic.toKeep(drafts, outbox, Object.keys(_temporary))
            if (made.text === _kept) {
                end()
                return done()
            }
            call("set_kept", [made.text], function (r) {
                if (r.ok !== undefined) {
                    _kept = made.text
                    keptWhy = made.all ? "" : "some of it is too long."
                } else {
                    keptWhy = Logic.clean(r.error.message)
                    // Or a message sent since would be offered again.
                    retryKept.restart()
                }
                end()
                done()
            })
        })
    }

    // Null takes it away. A picture or file that wasn't kept is there as `lost`, its name.
    function setDraft(k, draft) {
        if (draft)
            drafts.set(k, Object.assign({ chat: selectedKey }, draft))
        else
            drafts.delete(k)
        if (!saveDrafts.running)
            saveDrafts.start()
    }

    // What was written in a chat goes with it. `gone` says so of a key.
    function _forget(gone) {
        Array.from(drafts).forEach(function (d) {
            if (gone(d[0]) || gone(d[1].chat))
                drafts.delete(d[0])
        })
        Object.keys(outbox).forEach(function (k) {
            outbox[k] = outbox[k].filter(function (e) { return !gone(k) && !gone(e.chat) })
        })
        _outboxTouched()
        keep()
    }

    // What was written in the chats of accounts that are gone, as starts of their keys. Later, and only if they still are: an
    // adapter that restarted too quickly to be noticed has no accounts for a moment either.
    Timer {
        id: forgetGone
        property var accounts: []
        interval: store.forgetAfter
        onTriggered: {
            var back = accounts
            accounts = []
            store.adapters.forEach(function (a) {
                if (a.state !== "running")
                    return
                var here = a.accounts.map(function (x) { return JSON.stringify([a.module, x.id]).slice(0, -1) + "," })
                var left = back.filter(function (start) {
                    return start.indexOf(JSON.stringify([a.module]).slice(0, -1) + ",") === 0 && here.indexOf(start) < 0
                })
                store._forget(function (k) { return left.some(function (start) { return k.indexOf(start) === 0 }) })
            })
        }
    }

    // The last words before quitting, if the hub still gets them.
    Connections {
        target: Qt.application
        function onAboutToQuit() {
            if (saveDrafts.running)
                store.keep()
        }
    }

    Timer {
        id: saveDrafts
        interval: 500
        onTriggered: store.keep()
    }

    Timer {
        id: retryKept
        interval: store.retryDelay
        onTriggered: store.keptIn === "opening" ? store._loadKept() : store.keep()
    }

    // --- the open chat ---

    // `going` is for a message in it, which leaves a mark of unread until something was read.
    function open(place, going) {
        var k = place ? Logic.key(place) : ""
        var listed = index.byKey[k]
        if (place && k === selectedKey) {
            // Opened again, which is what ends "marked unread".
            if (main.paused && !going) {
                main.paused = false
                _unmark(place)
            }
            writing()
            return
        }
        _generation++
        viewing = null
        closePanel()
        selected = place
        titled = listed || null
        members = []
        threads = []
        main.open(place, listed ? listed.conversation.unread : 0, !!listed && listed.conversation.marked_unread)
        if (listed && listed.conversation.marked_unread && !going)
            _unmark(place)
        showRows()
        if (place)
            writing()
    }

    // Opens a chat at one of its messages, however far back.
    function goTo(place, key) {
        open(place, true)
        main.goTo(key)
    }

    function closePanel() {
        _panelAsked++
        panel = ""
        threadParent = null
        thread.open(null)
    }

    function showPanel(what) {
        if (panel === what)
            return closePanel()
        if (what !== "thread" && threadParent)
            closePanel()
        _panelAsked++
        panel = what
        refreshPanel()
    }

    function refreshOpen() {
        main.refresh()
        thread.refresh()
        refreshPanel()
    }

    function refreshPanel() {
        if (panel === "details")
            _refreshOf("members", function (list) { members = list })
        else if (panel === "threads" || panel === "thread" && main.indexOf(threadParent.key) < 0)
            _refreshOf("threads", function (list) {
                threads = list
                _renewParent(list)
            })
    }

    function _refreshOf(method, take) {
        if (!selected)
            return
        var generation = _generation
        var place = selected
        coalesce(method + ":" + generation, function (done) {
            call(method, [JSON.stringify(place)], function (r) {
                if (generation === _generation && r.ok !== undefined)
                    take(r.ok)
                if (method === "members")
                    _settle(Logic.key(place), ["set_role", "remove"])
                done()
            })
        })
    }

    // Keeps the message over the open thread as it is now.
    function _renewParent(list) {
        var now = threadParent && list.find(function (m) { return m.key === threadParent.key })
        if (now)
            threadParent = now
    }

    Connections {
        target: mainTimeline
        function onMessagesChanged() { store._renewParent(mainTimeline.messages) }
    }

    // Opens the thread on a message of the open chat, which may be one that has none yet.
    function openThread(message) {
        var asked = ++_panelAsked
        var chat = selected
        if (message.thread)
            return _showThread(message, message.thread.conversation)
        act(chat, { type: "thread", key: message.key }, "Couldn't open a thread", function (conversation) {
            // Unless the person closed it or opened something else meanwhile.
            if (asked === _panelAsked && conversation)
                _showThread(message, conversation)
        })
    }

    function _showThread(message, conversation) {
        panel = "thread"
        threadParent = message
        thread.open({ module: selected.module, account: selected.account, conversation: conversation },
                    message.thread ? message.thread.unread : 0)
    }

    // The thread as it was when the reply was written. An adapter that restarted may name another now.
    function openLost(entry) {
        _panelAsked++
        _showThread(entry.parent, entry.place.conversation)
    }

    // The view calls this again and again while the person can see it.
    function seen(time) {
        if (_seen && time - _seen > 3000) {
            unseen()
            refreshAll()
        }
        watched = true
        _seen = time
        if (!Logic.sameDay(now, time)) {
            now = time
            _reindex()
            main.arrange()
            thread.arrange()
        }
        if (time - _sampled < 1000)
            return
        _sampled = time
        main.seen()
        thread.seen()
    }

    // The app is hidden, or another one has the keyboard.
    function unseen() {
        watched = false
        main.unseen()
        thread.unseen()
        // Basecamp may be about to quit.
        if (saveDrafts.running)
            keep()
    }

    // --- read and unread ---

    // `known(key)` answers whether everything up to `last` was already read, given the last key marked.
    function markReadTo(place, last, known) {
        var k = Logic.key(place)
        var run = runOf(place)
        // A restarted adapter may have forgotten what it was told.
        var before = _read.get(k)
        if (before && before.run === run && known(before.key))
            return
        var mark = { run: run, key: last }
        _read.set(k, mark)
        call("act", [JSON.stringify(place), JSON.stringify({ type: "mark_read", key: last })], function (r) {
            if (r.ok === undefined && _read.get(k) === mark)
                _read.delete(k)
        })
    }

    function _unmark(place) {
        call("act", [JSON.stringify(place), JSON.stringify({ type: "mark_unread", on: false })], function (r) {
            refreshConversations()
        })
    }

    function isUnread(listed) {
        var c = listed.conversation
        return c.unread > 0 || c.marked_unread
    }

    function markUnread(listed) {
        if (Logic.key(listed.place) === selectedKey)
            main.paused = true
        act(listed.place, { type: "mark_unread", on: true }, "Couldn't mark it as unread", refreshConversations)
    }

    // `tries` counts the times that the messages were still loading.
    function markRead(listed, tries) {
        var place = listed.place
        var k = Logic.key(place)
        var what = "Couldn't mark it as read"
        if (k === selectedKey)
            main.paused = false
        call("window", [JSON.stringify(place), "", 1], function (r) {
            if (r.ok === undefined && r.error.code === "unavailable" && (tries || 0) < 8) {
                markTimer.waiting = markTimer.waiting.concat([{ listed: listed, tries: (tries || 0) + 1 }])
                return markTimer.restart()
            }
            if (r.ok === undefined)
                return _failed(what, r.error)
            var newest = r.ok.messages[r.ok.messages.length - 1]
            act(place, newest ? { type: "mark_read", key: newest.key } : { type: "mark_unread", on: false }, what,
                refreshConversations)
        })
    }

    // --- doing things ---

    function _failed(what, error) {
        noticed(error.code === "unavailable"
                ? what + ": no answer. It may or may not have happened."
                : what + ": " + Logic.clean(error.message))
    }

    // Reads again what is open of a place.
    function refreshPlace(place) {
        var k = Logic.key(place)
        if (k === main.key) {
            main.refresh()
            refreshPanel()
        }
        if (k === thread.key)
            thread.refresh()
    }

    // `done` gets the answer, and is not called on a failure.
    function act(place, action, what, done) {
        call("act", [JSON.stringify(place), JSON.stringify(action)], function (r) {
            if (r.ok === undefined)
                _failed(what, r.error)
            else if (done)
                done(r.ok)
            refreshPlace(place)
        })
    }

    // `attached` is what the hub made of a picked file or a recording, or null.
    function send(timeline, text, replyTo, attached) {
        var entry = {
            request: Date.now().toString(36) + "-" + (++_requests) + "-" + Math.random().toString(36).slice(2, 8),
            place: timeline.place, text: text, replyTo: replyTo || null, attached: attached || null,
            // The chat it belongs to, and the message its thread hangs from.
            chat: selectedKey, parent: timeline === thread ? threadParent : null,
            state: "sending", note: "", attempts: 0, due: 0, key: null,
            // The only one that may take it, as it knows whether it has already.
            run: runOf(timeline.place)
        }
        var k = Logic.key(entry.place)
        outbox[k] = (outbox[k] || []).concat([entry])
        timeline.paused = false
        timeline.sending()
        _outboxTouched()
        // Written down first: were the app to close in between, nobody would know that it may have been sent.
        keep(function () { _attempt(entry) })
    }

    // The open chat's replies that failed in a thread that isn't open.
    readonly property var lostReplies: Object.values(outbox).reduce(function (all, list) {
        return all.concat(list.filter(function (e) {
            return e.state === "failed" && e.parent && e.chat === selectedKey && Logic.key(e.place) !== threadTimeline.key
        }))
    }, [])

    // New lists, because a view of the same one would not look again.
    function _outboxTouched() {
        var next = {}
        Object.keys(outbox).forEach(function (k) {
            if (outbox[k].length)
                next[k] = outbox[k].slice()
        })
        outbox = next
    }

    function _remove(entry) {
        var k = Logic.key(entry.place)
        outbox[k] = (outbox[k] || []).filter(function (e) { return e.request !== entry.request })
        _outboxTouched()
    }

    function _attempt(entry) {
        // Its chat may have been left while it was written down.
        if (!(outbox[Logic.key(entry.place)] || []).some(function (e) { return e.request === entry.request }))
            return
        entry.state = "sending"
        entry.attempts++
        // None has had it yet.
        if (entry.run === "")
            entry.run = runOf(entry.place)
        _outboxTouched()
        var action = { type: "send", text: entry.text, reply_to: entry.replyTo, request: entry.request, run: entry.run || "" }
        if (entry.attached && !Logic.isPicture(entry.attached))
            Object.assign(action, { type: "send_file", file: entry.attached })
        else
            action.image = entry.attached || null
        call("act", [JSON.stringify(entry.place), JSON.stringify(action)], function (r) {
            if (r.ok !== undefined) {
                entry.state = "sent"
                entry.key = r.ok
                keep()
                var k = Logic.key(entry.place)
                if (k === main.key || k === thread.key) {
                    if (r.ok)
                        (k === main.key ? main : thread).sent(r.ok)
                    refreshPlace(entry.place)
                } else
                    _remove(entry)
                return
            }
            var a = adapter(entry.place.module)
            var sameRun = !mayDuplicate(entry) && a && a.state === "running"
            if (r.error.code === "unavailable" && sameRun && entry.attempts < 3) {
                entry.state = "waiting"
                entry.due = Date.now() + retryDelay * entry.attempts
            } else {
                entry.state = "failed"
                // A restarted adapter may have new keys for its messages.
                var unquoted = r.error.code === "not_found" && entry.replyTo && index.byKey[entry.chat]
                entry.note = r.error.code === "unavailable"
                        ? "No answer. It may or may not have been sent."
                        : unquoted ? "Not sent: the message it answers can't be found. Sent again, it goes without the quote."
                        : "Not sent: " + Logic.clean(r.error.message)
                if (unquoted)
                    entry.replyTo = null
                keep()
            }
            _outboxTouched()
            showRows()
        })
    }

    // Saves a message's picture or file in Downloads, next to what has its name already.
    function save(place, message) {
        var folder = Logic.path(StandardPaths.writableLocation(StandardPaths.DownloadLocation))
        callSlow("save_file", [JSON.stringify(place), message.key, folder, message.body.value.name], function (r) {
            if (r.ok === undefined)
                _failed("Couldn't save it", r.error)
            else
                noticed("Saved in Downloads: " + Logic.clean(r.ok))
        })
    }

    // The run that it was meant for may have sent it, and can't be asked any more.
    function mayDuplicate(entry) {
        return entry.run !== "" && entry.run !== runOf(entry.place)
    }

    function sendAgain(shown) {
        // A view has a copy of it.
        var entry = (outbox[Logic.key(shown.place)] || []).find(function (e) { return e.request === shown.request })
        if (!entry || entry.state !== "failed")
            return
        entry.attempts = 0
        // The warning that was shown is about what there is now. While there is none, the next time needs the same warning.
        entry.run = runOf(entry.place) || entry.run
        entry.state = "sending"
        _outboxTouched()
        showRows()
        keep(function () { _attempt(entry) })
    }

    function discard(entry) {
        _remove(entry)
        showRows()
        keep()
    }

    function dropSent(k, list) {
        var keys = list.map(function (m) { return m.key })
        ;(outbox[k] || []).slice().forEach(function (e) {
            if (e.state === "sent" || keys.indexOf(e.key) >= 0)
                _remove(e)
        })
    }

    function setMark(listed, change) {
        var mark = Object.assign({ pinned: false, muted: false, name: null }, listed.mark, change)
        // The next change may come before the list was read again.
        listed.mark = mark
        var saved = function (r) {
            if (r.ok === undefined)
                _failed("Couldn't save that", r.error)
            refreshConversations()
        }
        if (listed.space)
            call("set_space_mark", [listed.module, listed.account, listed.space.id, JSON.stringify(mark)], saved)
        else
            call("set_mark", [JSON.stringify(listed.place), JSON.stringify(mark)], saved)
    }

    // An empty name takes it away.
    function namePerson(module, address, name) {
        call("name_person", [module, address, name], function (r) {
            if (r.ok === undefined)
                _failed("Couldn't save the name", r.error)
            refreshConversations()
        })
    }

    function isVerified(module, address) {
        return !!verified[Logic.nameKey(module, address)]
    }

    // Comparing addresses only proves something where an address is its owner's key.
    function canVerify(module) {
        var a = adapter(module)
        return !!a && !!a.info.address_is_key
    }

    function verifyPerson(module, address, on) {
        call("verify_person", [module, address, on], function (r) {
            if (r.ok === undefined)
                _failed("Couldn't save that", r.error)
            refreshConversations()
        })
    }

    // The name given to a chat as it was started belongs to its person, whose address the adapter knows best.
    function _nameNew() {
        var listed = _toName ? index.byKey[_toName.key] : null
        if (!listed)
            return
        var name = _toName.name
        _toName = null
        if (listed.conversation.peer)
            namePerson(listed.place.module, listed.conversation.peer, name)
        else
            setMark(listed, { name: name })
    }

    // Invites being answered and chats being left, by place.
    property var waiting: ({})

    // `stays` says that the chat is still there to read after leaving it.
    function _slow(method, place, what, stays) {
        var k = Logic.key(place)
        waiting[k] = method
        waiting = Object.assign({}, waiting)
        callSlow(method, [JSON.stringify(place)], function (r) {
            delete waiting[k]
            waiting = Object.assign({}, waiting)
            if (r.ok === undefined)
                _failed(what, r.error)
            else if (method === "leave" && !stays) {
                if (k === selectedKey)
                    open(null)
                _forget(function (x) { return x === k })
            }
            refreshConversations()
            if (k === selectedKey)
                refreshOpen()
        })
    }

    function accept(place) {
        _slow("accept_invite", place, "Couldn't join")
    }

    function leave(place) {
        var listed = index.byKey[Logic.key(place)]
        _slow("leave", place, "Couldn't leave", !!listed && Logic.keptWhenLeft(listed))
    }

    // --- running a group ---

    // Changes on their way, by place, as {change, taken}. One that was taken stays until the list or the members were read
    // again, or the old state would show once more.
    property var _changes: ({})

    // A change was taken, or wasn't.
    signal managed(string key, var change, bool ok)

    // Those of one type that are on their way: asked for here just now, or that the adapter still waits for.
    function changing(place, type) {
        if (!place)
            return []
        var k = Logic.key(place)
        var listed = index.byKey[k]
        return (_changes[k] || []).map(function (c) { return c.change })
                                  .concat(listed && listed.conversation.changing || [])
                                  .filter(function (c) { return c.type === type })
    }

    function _setChanges(k, list) {
        var next = Object.assign({}, _changes)
        next[k] = list
        if (!list.length)
            delete next[k]
        _changes = next
    }

    function _settle(k, types) {
        var all = _changes[k] || []
        var left = all.filter(function (c) { return !c.taken || types.indexOf(c.change.type) < 0 })
        if (left.length < all.length)
            _setChanges(k, left)
    }

    function manage(place, change, what) {
        var k = Logic.key(place)
        var entry = { change: change, taken: false }
        _setChanges(k, (_changes[k] || []).concat([entry]))
        callSlow("manage", [JSON.stringify(place), JSON.stringify(change)], function (r) {
            entry.taken = r.ok !== undefined
            if (!entry.taken) {
                _failed(what, r.error)
                _setChanges(k, _changes[k].filter(function (c) { return c !== entry }))
            }
            managed(k, change, entry.taken)
            refreshConversations()
            refreshPlace(place)
        })
    }

    // Tells `done` whether somebody else should be made an admin before we leave. Not knowing is no reason to stay.
    function needsAdmin(listed, done) {
        if (listed.conversation.kind === "direct" || listed.conversation.leaving === "forgotten" || Logic.isEnded(listed))
            return done(false)
        call("members", [JSON.stringify(listed.place)], function (r) {
            done(r.ok !== undefined && Logic.onlyAdmin(r.ok))
        }, 3000)
    }

    function openChat(module, accountId, address, name, done) {
        callSlow("open_chat", [module, accountId, address], function (r) {
            if (r.ok !== undefined && name)
                _toName = { key: Logic.key(r.ok), name: name }
            refreshConversations()
            done(r)
        })
    }

    function createGroup(module, accountId, name, done) {
        callSlow("create_group", [module, accountId, name], function (r) {
            refreshConversations()
            done(r)
        })
    }

    function invite(place, addresses, done) {
        callSlow("invite", [JSON.stringify(place), JSON.stringify(addresses)], done)
    }

    function inviteLink(place, done) {
        callSlow("invite_link", [JSON.stringify(place)], done)
    }

    // A chat with someone in particular, opened when it is there. By place, `waiting` says it is on its way.
    function message(module, accountId, address, from) {
        var k = from ? Logic.key(from) : ""
        var at = selectedKey
        if (k) {
            waiting[k] = "open_chat"
            waiting = Object.assign({}, waiting)
        }
        openChat(module, accountId, address, "", function (r) {
            if (k) {
                delete waiting[k]
                waiting = Object.assign({}, waiting)
            }
            if (r.ok === undefined)
                return _failed("Couldn't start a chat", r.error)
            // It may be a chat that was there already, with a draft of its own.
            var to = Logic.key(r.ok)
            if (from && to !== k && to !== selectedKey && drafts.has(k) && !drafts.has(to)) {
                setDraft(to, Object.assign({}, drafts.get(k), { replyTo: null, chat: to }))
                setDraft(k, null)
            }
            // Unless the person went elsewhere while it was made.
            if (at === selectedKey)
                open(r.ok)
            else
                noticed("The new chat is ready.")
        })
    }

    // Goes on with the person of an ended chat, taking what was written along.
    function continueChat(listed) {
        message(listed.place.module, listed.place.account, listed.conversation.peer, listed.place)
    }

    function disconnect(module) {
        call("disconnect_adapter", [module], function (r) {
            if (r.ok === undefined)
                _failed("Couldn't disconnect", r.error)
            if (selected && selected.module === module && r.ok !== undefined)
                open(null)
            refreshAdapters()
            refreshConversations()
        })
    }

    // --- what comes from outside the app ---

    function _takeLink() {
        if (!backend.link)
            return
        var asked = JSON.parse(backend.link)
        backend.linkTaken()
        var link = Logic.asked(asked.intent, asked.params)
        if (link)
            linkOpened(link)
    }

    function handleIntent(requestId, intent, params, requester) {
        var link = Logic.asked(intent, params)
        if (link) {
            bridge.respond(requestId, true, {}, "")
            linkOpened(link)
        } else if (intent !== "chat.adapter.register") {
            bridge.respond(requestId, false, null, "bad_request")
        } else if (registering || (confirm && !confirm.refusal)) {
            bridge.respond(requestId, false, null, "failed")
        } else {
            _register(String(params.module), requestId, String(requester))
        }
    }

    // `requestId` and `requester` are null when the person started from here.
    function _register(module, requestId, requester) {
        registering = true
        confirm = null
        var end = function (ok, error) {
            registering = false
            if (requestId !== null)
                bridge.respond(requestId, ok, ok ? {} : null, error)
        }
        var unreachable = function (r) {
            noticed("Couldn't connect " + Logic.clean(module) + ": " + Logic.clean(r.error.message))
            end(false, "failed")
        }
        call("adapters", [], function (list) {
            if (list.ok === undefined)
                return unreachable(list)
            _setAdapters(list.ok)
            var known = adapter(module)
            if (known) {
                noticed(Logic.clean(known.info.protocol) + " is already connected.")
                return end(true, "")
            }
            call("inspect_adapter", [module], function (r) {
                if (r.ok === undefined)
                    return unreachable(r)
                var info = r.ok
                var refusal = ""
                if (!Logic.compatible(info.contract))
                    refusal = "It speaks version " + Logic.clean(info.contract) + " of the chat contract, and this "
                            + "version of Hurdling Cats needs " + Logic.CONTRACT + ". Update whichever is older."
                else if (requester !== null && info.settings_app !== requester)
                    refusal = "The request came from the app \"" + Logic.clean(requester) + "\", but this adapter "
                            + "names \"" + Logic.clean(info.settings_app) + "\" as its settings app."
                if (refusal) {
                    end(false, "failed")
                    confirm = { module: module, requester: requester, info: info, refusal: refusal, requestId: null }
                    return
                }
                registering = false
                confirm = { module: module, requester: requester, info: info, refusal: "", requestId: requestId }
            })
        })
    }

    function answerConfirm(yes) {
        var asked = confirm
        confirm = null
        if (!asked || asked.refusal)
            return
        var respond = function (ok, error) {
            if (asked.requestId !== null)
                bridge.respond(asked.requestId, ok, ok ? {} : null, error)
        }
        if (!yes)
            return respond(false, "cancelled")
        registering = true
        call("connect_adapter", [asked.module], function (r) {
            registering = false
            if (r.ok === undefined)
                _failed("Couldn't connect", r.error)
            respond(r.ok !== undefined, r.ok !== undefined ? "" : "failed")
            refreshAdapters()
            refreshConversations()
        })
    }

    function addAccount() {
        bridge.request("chat.account.add", {}, function (res) {
            if (res.ok) {
                var module = res.data && typeof res.data.module === "string" ? res.data.module : ""
                if (module && !adapter(module) && !registering && !confirm)
                    _register(module, null, null)
                else
                    refreshAdapters()
            } else if (res.error === "unavailable") {
                noticed("No installed app can add a chat account. Install a protocol's settings app in Basecamp first.")
            } else if (res.error !== "cancelled") {
                noticed("Adding an account didn't finish (" + Logic.clean(res.error) + ").")
            }
        })
    }

    function launch(app) {
        bridge.request("basecamp.apps.launch", { app: app }, function (res) {
            if (!res.ok)
                noticed("Couldn't open " + Logic.clean(app) + ".")
        })
    }

    // Opening an adapter's settings app is what loads the adapter. One at a time, then back here.
    function startReconnect() {
        if (reconnect)
            return
        notReconnected = []
        reconnect = {
            queue: adapters.filter(function (a) { return a.state === "not_running" })
                           .map(function (a) { return a.module }),
            current: "", failed: []
        }
        _nextReconnect()
    }

    function _nextReconnect() {
        launchTimer.stop()
        var module = reconnect.queue.shift()
        if (module === undefined) {
            notReconnected = reconnect.failed
            reconnect = null
            if (notReconnected.length)
                noticed(notReconnected.map(whyNot).join(" "))
            launch(selfApp)
            return
        }
        reconnect.current = module
        launchTimer.restart()
        var a = adapter(module)
        if (a)
            launch(a.info.settings_app)
        refreshAdapters()
    }

    function whyNot(module) {
        var a = adapter(module)
        return a ? Logic.clean(a.info.protocol) + " didn't start. Close the app \"" + Logic.clean(a.info.settings_app)
                   + "\" in Basecamp, then reconnect." : ""
    }

    function _stepReconnect() {
        notReconnected = notReconnected.filter(function (m) {
            var a = adapter(m)
            return a && a.state !== "running"
        })
        if (!reconnect || !reconnect.current)
            return
        var a = adapter(reconnect.current)
        if (!a || a.state !== "not_running") {
            reconnect.current = ""
            launchTimer.stop()
            shownTimer.since = Date.now()
            shownTimer.restart()
        }
    }

    // The adapter runs before its settings app is on screen, and that app takes the screen when it
    // gets there. Moving on earlier would leave the person looking at it.
    Timer {
        id: shownTimer
        property double since: 0
        interval: 50
        repeat: true
        onTriggered: {
            if (!store.shown || Date.now() - since >= store.showWait) {
                stop()
                store._nextReconnect()
            }
        }
    }

    Timer {
        id: launchTimer
        interval: store.launchWait
        onTriggered: {
            store.reconnect.failed.push(store.reconnect.current)
            store.reconnect.current = ""
            store._nextReconnect()
        }
    }

    Timer {
        id: retryLoad
        interval: 2000
        onTriggered: store.refreshAll()
    }

    Timer {
        interval: Math.max(50, store.retryDelay / 4)
        repeat: true
        running: Object.values(store.outbox).some(function (l) { return l.some(function (e) { return e.state === "waiting" }) })
        onTriggered: Object.values(store.outbox).forEach(function (list) {
            list.filter(function (e) { return e.state === "waiting" && e.due <= Date.now() })
                .forEach(function (e) {
                    if (!store.mayDuplicate(e))
                        return store._attempt(e)
                    e.state = "failed"
                    e.note = "No answer. It may or may not have been sent."
                    store._outboxTouched()
                    store.showRows()
                    store.keep()
                })
        })
    }

    Connections {
        target: store.bridge
        ignoreUnknownSignals: true

        function onIntentRequested(requestId, intent, params, requesterName) {
            store.handleIntent(requestId, intent, params, requesterName)
        }

        function onViewModuleReadyChanged(module, ready) {
            if (module !== store.selfApp)
                return
            if (ready)
                return store._start()
            // It stopped, so nobody answers any more. Basecamp says to open the app again.
            store.backend = null
            Array.from(store._waiting.keys()).forEach(function (id) { store._answered(id, '{"error":"unavailable"}') })
        }
    }

    Component.onCompleted: _start()
}
