import QtQuick

// The pictures on screen and the last ones that were. Basecamp takes each one's bytes once and answers a URL for it.
Item {
    id: root

    required property var store
    // Basecamp's, or a stand-in for it in tests.
    property var host: typeof SandboxImages !== "undefined" ? SandboxImages : null
    // An adapter takes six calls at once, and its chats need some of them.
    readonly property int atOnce: 2
    // At up to 1 MiB each from the hub, well within the 64 MiB that Basecamp holds for one app.
    property int most: 40

    // By id: {source, error}. Nothing for one on its way.
    property var got: ({})
    // By id: how many items show it, and what to ask for.
    property var _shown: new Map()
    property var _asks: new Map()
    // The last one asked for is first: it is what the person is looking at.
    property var _queue: []
    property int _running: 0
    // Those in `got`, the longest unseen first.
    property var _order: []
    // The protocols' icons by their data URLs: few, small and always on screen, so they stay.
    property var _icons: ({})

    // Where Basecamp shows an icon, or "".
    function icon(url) {
        if (!url || !host)
            return ""
        if (!_icons[url])
            _icons[url] = host.sourceFor(url)
        return _icons[url] || ""
    }

    // `what` is {id, place, key} for a message's picture, or {id, image} for one that we have.
    function show(what) {
        var id = what.id
        _shown.set(id, (_shown.get(id) || 0) + 1)
        _asks.set(id, what)
        _order = _order.filter(function (o) { return o !== id })
        if (got[id])
            _order.push(id)
        else if (what.image)
            _take(id, "data:" + what.image.mime + ";base64," + what.image.data)
        else
            _want(id)
    }

    function hide(id) {
        var left = _shown.get(id) - 1
        if (left > 0) {
            _shown.set(id, left)
            return
        }
        _shown.delete(id)
        _queue = _queue.filter(function (q) { return q !== id })
        _tidy()
    }

    function again(id) {
        _set(id, undefined)
        _want(id)
    }

    function _want(id) {
        _queue = [id].concat(_queue.filter(function (q) { return q !== id }))
        // After the other rows that appear with this one, so that the newest of them is first.
        Qt.callLater(_next)
    }

    function _next() {
        while (_running < atOnce && _queue.length) {
            var id = _queue.shift()
            if (!got[id])
                _fetch(id, _asks.get(id))
        }
    }

    function _fetch(id, what) {
        _running++
        store.callSlow("image", [JSON.stringify(what.place), what.key], function (r) {
            _running--
            if (r.ok !== undefined)
                _take(id, r.ok)
            else
                _set(id, { source: "", error: r.error.message })
            _next()
        })
    }

    function _take(id, url) {
        var source = host ? host.sourceFor(url) : ""
        _order = _order.filter(function (o) { return o !== id }).concat([id])
        _set(id, { source: source, error: source ? "" : "Basecamp can't show it" })
        _tidy()
    }

    function _set(id, value) {
        var next = Object.assign({}, got)
        if (value)
            next[id] = value
        else
            delete next[id]
        got = next
    }

    function _tidy() {
        var spare = _order.length - most
        var gone = _order.filter(function (id) { return !_shown.has(id) && spare-- > 0 })
        if (!gone.length)
            return
        var next = Object.assign({}, got)
        var sources = gone.map(function (id) {
            var source = next[id].source
            delete next[id]
            _asks.delete(id)
            return source
        })
        _order = _order.filter(function (id) { return gone.indexOf(id) < 0 })
        got = next
        // Two messages with the same picture have the same URL.
        var used = Object.values(next).map(function (g) { return g.source })
        sources.forEach(function (s) { if (s && host && used.indexOf(s) < 0) host.release(s) })
    }
}
