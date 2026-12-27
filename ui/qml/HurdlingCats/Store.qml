import QtQuick

import "logic.js" as Logic

// All the app's state and every call it makes. The views only read it and call its functions.
Item {
    id: store

    // Basecamp's `logos`, or a stand-in for it in tests.
    property var bridge: null
    // Whether the open chat is the page shown, and scrolled to its newest message.
    property bool chatShown: true
    property bool atBottom: true

    readonly property string hubModule: "hurdling_cats_module"
    readonly property string selfApp: "hurdling_cats_ui"
    readonly property int pageSize: 50
    property int retryDelay: 2000
    property int launchWait: 12000
    property int showWait: 4000
    // Whether this app is the one Basecamp shows. The view keeps it current.
    property bool shown: true

    property bool loaded: false
    property var adapters: []
    property var conversations: []
    property string query: ""
    readonly property ListModel chats: ListModel {}

    // The open chat, as a place, or null.
    property var selected: null
    readonly property string selectedKey: selected ? Logic.key(selected) : ""
    readonly property var current: conversations.find(function (c) { return Logic.key(c.place) === selectedKey }) || null
    // Newest first, as {key, json}.
    readonly property ListModel messages: ListModel {}
    property string older: ""
    property bool windowLoaded: false
    property bool loadingOlder: false
    property string windowError: ""
    property var members: []
    property bool membersWanted: false

    // By Logic.key(place).
    property var drafts: ({})
    property var outbox: ({})
    readonly property var pendingSends: outbox[selectedKey] || []

    property string notice: ""

    // The adapter waiting for the person's yes or no, or a refusal to show.
    property var confirm: null
    property bool registering: false

    property var reconnect: null
    property var notReconnected: []

    property int _generation: 0
    property var _busy: ({})
    property var _epochs: ({})
    property var _read: ({})
    property int _requests: 0
    property double _seen: 0

    // --- calls ---

    function call(method, args, done, timeout) {
        bridge.callModuleAsync(hubModule, method, args, function (payload) {
            done(Logic.reply(payload))
        }, timeout || 15000)
    }

    // Calls that wait for a protocol's network.
    function callSlow(method, args, done) {
        call(method, args, done, 65000)
    }

    // One run of `job` at a time. Asking while it runs makes it run once more afterwards.
    function _coalesce(name, job) {
        if (_busy[name] !== undefined) {
            _busy[name] = job
            return
        }
        _busy[name] = null
        job(function () {
            var again = _busy[name]
            delete _busy[name]
            if (again)
                _coalesce(name, again)
        })
    }

    function refreshAll() {
        refreshAdapters()
        refreshConversations()
        refreshWindow()
        refreshMembers()
    }

    function refreshAdapters() {
        _coalesce("adapters", function (done) {
            call("adapters", [], function (r) {
                if (r.ok !== undefined)
                    _setAdapters(r.ok)
                done()
            })
        })
    }

    function _setAdapters(list) {
        // Counts how often each adapter stopped: it forgets send requests when it does.
        list.forEach(function (a) {
            var before = adapter(a.module)
            if (before && before.state === "running" && a.state !== "running")
                _epochs[a.module] = (_epochs[a.module] || 0) + 1
        })
        adapters = list
        _stepReconnect()
    }

    function adapter(module) {
        return adapters.find(function (a) { return a.module === module }) || null
    }

    function account(place) {
        var a = place ? adapter(place.module) : null
        return a ? a.accounts.find(function (x) { return x.id === place.account }) || null : null
    }

    function refreshConversations() {
        _coalesce("conversations", function (done) {
            call("conversations", [], function (r) {
                if (r.ok !== undefined) {
                    conversations = r.ok
                    loaded = true
                    _showChats()
                } else {
                    retryLoad.restart()
                }
                done()
            })
        })
    }

    function _showChats() {
        Logic.sync(chats, conversations.filter(function (c) { return Logic.matches(c, query) }),
                   function (c) { return Logic.key(c.place) })
    }

    onQueryChanged: _showChats()

    // --- the open chat ---

    function open(place) {
        if (place && Logic.key(place) === selectedKey)
            return
        _generation++
        selected = place
        messages.clear()
        older = ""
        windowLoaded = false
        loadingOlder = false
        windowError = ""
        members = []
        atBottom = true
        refreshWindow()
        refreshMembers()
    }

    function _window(place, before, limit, done) {
        call("window", [JSON.stringify(place), before, limit], done)
    }

    // Reads again everything that was on screen, which edits and reactions may have changed.
    function refreshWindow() {
        if (!selected)
            return
        var generation = _generation
        var place = selected
        _coalesce("window:" + generation, function (done) {
            if (generation !== _generation) {
                done()
                return
            }
            var wanted = Math.max(pageSize, messages.count)
            var oldest = messages.count ? messages.get(messages.count - 1).key : ""
            var page = function (before, newer) {
                var limit = Math.min(200, before === "" ? wanted : wanted - newer.length + pageSize)
                _window(place, before, Math.max(1, limit), function (r) {
                    if (generation !== _generation) {
                        done()
                    } else if (r.ok === undefined) {
                        if (before !== "" && r.error.code === "not_found") {
                            _apply(newer, "more")
                        } else {
                            windowError = r.error.message
                        }
                        done()
                    } else {
                        var all = r.ok.messages.concat(newer)
                        var at = all.findIndex(function (m) { return m.key === oldest })
                        if (oldest === "" || at >= 0 || r.ok.older !== "more" || r.ok.messages.length === 0
                                || all.length >= wanted + 200) {
                            // No further back than what was loaded before.
                            _apply(at > 0 ? all.slice(at) : all, at > 0 ? "more" : r.ok.older)
                            done()
                        } else {
                            page(r.ok.messages[0].key, all)
                        }
                    }
                })
            }
            page("", [])
        })
    }

    // `list` is oldest first.
    function _apply(list, olderThan) {
        Logic.sync(messages, list.slice().reverse(), function (m) { return m.key })
        older = olderThan
        windowError = ""
        windowLoaded = true
        _dropSent(list)
    }

    function loadOlder() {
        var name = "window:" + _generation
        if (!selected || older !== "more" || !messages.count || _busy[name] !== undefined)
            return
        var generation = _generation
        var place = selected
        loadingOlder = true
        _coalesce(name, function (done) {
            _window(place, messages.get(messages.count - 1).key, pageSize, function (r) {
                if (generation !== _generation) {
                    done()
                    return
                }
                loadingOlder = false
                var startOver = r.ok === undefined && r.error.code === "not_found"
                if (r.ok !== undefined) {
                    for (var i = r.ok.messages.length - 1; i >= 0; --i) {
                        var m = r.ok.messages[i]
                        messages.append({ key: m.key, json: JSON.stringify(m) })
                    }
                    older = r.ok.older
                    windowError = ""
                } else if (startOver) {
                    // The adapter started over and the keys are new ones.
                    messages.clear()
                } else {
                    windowError = r.error.message
                }
                done()
                if (startOver)
                    refreshWindow()
            })
        })
    }

    function refreshMembers() {
        if (!selected || !membersWanted)
            return
        var generation = _generation
        var place = selected
        _coalesce("members:" + generation, function (done) {
            call("members", [JSON.stringify(place)], function (r) {
                if (generation === _generation && r.ok !== undefined)
                    members = r.ok
                done()
            })
        })
    }

    onMembersWantedChanged: refreshMembers()

    // The view calls this every second that the person can see it.
    function seen(now) {
        if (_seen && now - _seen > 3000)
            refreshAll()
        _seen = now
        _markRead()
    }

    function _markRead() {
        if (!selected || !chatShown || !atBottom || !messages.count || !current || !current.conversation.unread)
            return
        var newest = messages.get(0).key
        var k = selectedKey
        // A restarted adapter may have forgotten what it was told.
        var mark = (_epochs[selected.module] || 0) + " " + newest
        if (_read[k] === mark)
            return
        _read[k] = mark
        call("act", [JSON.stringify(selected), JSON.stringify({ type: "mark_read", key: newest })], function (r) {
            if (r.ok === undefined)
                delete _read[k]
        })
    }

    // --- doing things ---

    function _failed(what, error) {
        notice = error.code === "unavailable"
                ? what + ": no answer. It may or may not have happened."
                : what + ": " + Logic.clean(error.message)
    }

    // Edit, delete, react and retry.
    function act(action, what) {
        var place = selected
        call("act", [JSON.stringify(place), JSON.stringify(action)], function (r) {
            if (r.ok === undefined)
                _failed(what, r.error)
            refreshWindow()
        })
    }

    function send(text, replyTo) {
        var entry = {
            request: Date.now().toString(36) + "-" + (++_requests) + "-" + Math.random().toString(36).slice(2, 8),
            place: selected, text: text, replyTo: replyTo || null,
            state: "sending", note: "", attempts: 0, due: 0, key: null,
            epoch: _epochs[selected.module] || 0
        }
        var k = Logic.key(entry.place)
        outbox[k] = (outbox[k] || []).concat([entry])
        _outboxTouched()
        _attempt(entry)
    }

    function _outboxTouched() {
        outbox = Object.assign({}, outbox)
    }

    function _remove(entry) {
        var k = Logic.key(entry.place)
        outbox[k] = (outbox[k] || []).filter(function (e) { return e.request !== entry.request })
        _outboxTouched()
    }

    function _attempt(entry) {
        entry.state = "sending"
        entry.attempts++
        _outboxTouched()
        var action = { type: "send", text: entry.text, reply_to: entry.replyTo, request: entry.request }
        call("act", [JSON.stringify(entry.place), JSON.stringify(action)], function (r) {
            if (r.ok !== undefined) {
                entry.state = "sent"
                entry.key = r.ok
                if (Logic.key(entry.place) === selectedKey)
                    refreshWindow()
                else
                    _remove(entry)
                return
            }
            var a = adapter(entry.place.module)
            // The same request id only protects against a second copy while the adapter runs.
            var sameRun = (_epochs[entry.place.module] || 0) === entry.epoch && a && a.state === "running"
            if (r.error.code === "unavailable" && sameRun && entry.attempts < 3) {
                entry.state = "waiting"
                entry.due = Date.now() + retryDelay * entry.attempts
            } else {
                entry.state = "failed"
                entry.note = r.error.code === "unavailable"
                        ? "No answer. It may or may not have been sent."
                        : "Not sent: " + Logic.clean(r.error.message)
            }
            _outboxTouched()
        })
    }

    function mayDuplicate(entry) {
        return (_epochs[entry.place.module] || 0) !== entry.epoch
    }

    function sendAgain(entry) {
        entry.attempts = 0
        entry.epoch = _epochs[entry.place.module] || 0
        _attempt(entry)
    }

    function discard(entry) {
        _remove(entry)
    }

    function _dropSent(list) {
        var keys = list.map(function (m) { return m.key })
        pendingSends.slice().forEach(function (e) {
            if (e.state === "sent" || keys.indexOf(e.key) >= 0)
                _remove(e)
        })
    }

    function setMark(listed, change, done) {
        var mark = Object.assign({ pinned: false, muted: false, name: null }, listed.mark, change)
        call("set_mark", [JSON.stringify(listed.place), JSON.stringify(mark)], function (r) {
            if (r.ok === undefined)
                _failed("Could not save that", r.error)
            refreshConversations()
            if (done)
                done(r)
        })
    }

    // Invites being answered and chats being left, by place.
    property var waiting: ({})

    function _slow(method, place, what) {
        var k = Logic.key(place)
        waiting[k] = method
        waiting = Object.assign({}, waiting)
        callSlow(method, [JSON.stringify(place)], function (r) {
            delete waiting[k]
            waiting = Object.assign({}, waiting)
            if (r.ok === undefined)
                _failed(what, r.error)
            else if (method === "leave" && k === selectedKey)
                open(null)
            refreshConversations()
            if (k === selectedKey) {
                refreshWindow()
                refreshMembers()
            }
        })
    }

    function accept(place) {
        _slow("accept_invite", place, "Could not accept the invitation")
    }

    function leave(place) {
        _slow("leave", place, "Could not leave")
    }

    function openChat(module, accountId, address, done) {
        callSlow("open_chat", [module, accountId, address], function (r) {
            refreshConversations()
            done(r)
        })
    }

    function disconnect(module) {
        call("disconnect_adapter", [module], function (r) {
            if (r.ok === undefined)
                _failed("Could not disconnect", r.error)
            if (selected && selected.module === module && r.ok !== undefined)
                open(null)
            refreshAdapters()
            refreshConversations()
        })
    }

    // --- connecting adapters ---

    function handleIntent(requestId, intent, params, requester) {
        if (intent !== "chat.adapter.register") {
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
            notice = "Could not connect " + Logic.clean(module) + ": " + Logic.clean(r.error.message)
            end(false, "failed")
        }
        call("adapters", [], function (list) {
            if (list.ok === undefined)
                return unreachable(list)
            _setAdapters(list.ok)
            var known = adapter(module)
            if (known) {
                notice = Logic.clean(known.info.protocol) + " is already connected."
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
                _failed("Could not connect", r.error)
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
                notice = "No installed app can add a chat account. Install a protocol's settings app."
            } else if (res.error !== "cancelled") {
                notice = "Adding an account did not finish (" + Logic.clean(res.error) + ")."
            }
        })
    }

    function launch(app) {
        bridge.request("basecamp.apps.launch", { app: app }, function (res) {
            if (!res.ok)
                notice = "Could not open " + Logic.clean(app) + "."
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
                .forEach(function (e) { store._attempt(e) })
        })
    }

    Connections {
        target: store.bridge
        ignoreUnknownSignals: true

        function onModuleEventReceived(module, event, data) {
            if (module !== store.hubModule)
                return
            if (event === "adapters_changed") {
                store.refreshAll()
            } else if (event === "conversations_changed") {
                store.refreshConversations()
            } else if (event === "changed") {
                var place = null
                try { place = JSON.parse(data[0]) } catch (e) { return }
                if (store.selected && Logic.key(place) === store.selectedKey) {
                    store.refreshWindow()
                    store.refreshMembers()
                }
            }
        }

        function onIntentRequested(requestId, intent, params, requesterName) {
            store.handleIntent(requestId, intent, params, requesterName)
        }
    }

    Component.onCompleted: {
        if (!bridge)
            return
        ;["adapters_changed", "conversations_changed", "changed"].forEach(function (e) {
            bridge.onModuleEvent(hubModule, e)
        })
        refreshAll()
    }
}
