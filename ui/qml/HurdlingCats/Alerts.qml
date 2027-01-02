import QtQuick

import "logic.js" as Logic

// Tells the person of new messages while they do something else, with the desktop's notifications and a number on
// Basecamp's icon. Basecamp offers neither, so the hub asks the desktop.
Item {
    id: alerts

    required property var store

    // Why the desktop shows none, or "".
    property string why: ""
    // Not before the hub has said what the person chose.
    readonly property string level: store._uiLoaded ? store.ui.alerts : "off"
    readonly property int count: level === "off" ? 0 : Logic.waiting(store.index)

    // How much was new in each chat when it was last listed. Chats of an adapter that stopped stay, or all that is unread
    // in them would be news once it is back.
    property var _known: ({})
    // Accounts that were online when the list was read before, so that a chat that wasn't in it is a new one. One that
    // is still opening may have no chats yet.
    property var _online: ({})
    // The chats that have a notification, as far as we know, by their keys.
    property var _told: new Map()
    // What to ask of the desktop, by chat: one thing at a time, and of a chat only the last. However slow the desktop
    // is, it takes up one of the hub's threads.
    property var _due: new Map()

    onCountChanged: _ask("count", "set_count", [count])
    // What is there may show more than was chosen now.
    onLevelChanged: forget("")
    // The desktop keeps them when Basecamp quits. When it closes only this app, the backend takes them away.
    Connections {
        target: Qt.application
        function onAboutToQuit() { store.call("clear_notifications", [], function () {}) }
    }

    // What an earlier start of this app left.
    function start() {
        _ask("all", "clear_notifications", [])
    }

    // The list was read again.
    function look() {
        store.index.conversations.forEach(function (l) {
            var k = Logic.key(l.place)
            var n = Logic.calling(store.index, l)
            var before = _known[k] !== undefined ? _known[k] : _online[_account(l.place.module, l.place.account)] ? 0 : n
            _known[k] = n
            if (n > before && !store.watched && level !== "off")
                _tell(k, l, n)
            else if (n < before)
                _withdraw(k)
        })
        store.adapters.forEach(function (a) {
            a.accounts.forEach(function (x) {
                if (x.state.type !== "online")
                    return
                var start = _account(a.module, x.id)
                _online[start] = true
                // Left, or an invitation that was declined elsewhere.
                Array.from(_told.keys()).forEach(function (k) {
                    if (k.indexOf(start) === 0 && !store.index.byKey[k])
                        _withdraw(k)
                })
            })
        })
    }

    // How the keys of its chats start.
    function _account(module, id) {
        return JSON.stringify([module, id]).slice(0, -1) + ","
    }

    function _tell(k, listed, n) {
        var account = store.account(listed.place)
        // The desktop may write down what it showed, and of a throwaway identity nothing may be.
        var what = Logic.alert(listed, n, !account || account.temporary ? "bare" : level)
        _told.set(k, listed.place)
        _ask(k, "notify", [JSON.stringify(listed.place), what.title, what.text])
    }

    function _withdraw(k) {
        if (!_told.has(k))
            return
        _ask(k, "withdraw", [JSON.stringify(_told.get(k))])
        _told.delete(k)
    }

    function _ask(k, method, args) {
        if (!store.bridge)
            return
        _due.set(k, { method: method, args: args })
        store.coalesce("desktop", _next)
    }

    function _next(done) {
        if (!_due.size)
            return done()
        var first = Array.from(_due)[0], now = first[1]
        _due.delete(first[0])
        store.call(now.method, now.args, function (r) {
            if (now.method === "notify")
                why = r.ok !== undefined ? "" : Logic.clean(r.error.message)
            _next(done)
        })
    }

    // Takes away the notifications of chats whose key starts so.
    function forget(start) {
        Array.from(_told.keys()).filter(function (k) { return k.indexOf(start) === 0 }).forEach(_withdraw)
    }

    function clicked(json) {
        var place = null
        try { place = JSON.parse(json) } catch (e) { return }
        store.launch(store.selfApp)
        if (!place || !store.index.byKey[Logic.key(place)])
            return
        store.called()
        store.open(place)
    }
}
