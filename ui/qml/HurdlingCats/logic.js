.pragma library

// The contract this app was written against. While it is 0.x, the first two numbers must match.
var CONTRACT = "0.1"

function compatible(version) {
    var v = String(version)
    var dot = v.lastIndexOf(".")
    return dot > 0 && v.slice(0, dot) === CONTRACT
}

// Text from the network, made safe to show: no control characters and nothing that reorders
// what is around it. It is still only ever shown as plain text.
function clean(text, multiline) {
    var s = String(text === undefined || text === null ? "" : text)
    if (!multiline)
        s = s.replace(/[\r\n\t\u2028\u2029]+/g, " ")
    return s.replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, "")
}

var MAX_SHOWN = 20000

function cut(text) {
    var s = clean(text, true)
    return s.length > MAX_SHOWN ? s.slice(0, MAX_SHOWN) + "\n[cut: the message is longer than can be shown]" : s
}

// A bridge payload as the hub's reply: {ok} or {error: {code, message}}.
function reply(payload) {
    var value = null
    try {
        value = JSON.parse(payload)
        if (typeof value === "string")
            value = JSON.parse(value)
    } catch (e) {
        return failure("failed", "unreadable reply")
    }
    if (value && typeof value === "object") {
        if (value.error !== undefined && typeof value.error === "object")
            return value
        // The bridge's own errors: the hub never answered.
        if (value.error !== undefined)
            return failure("unavailable", "no answer from Hurdling Cats")
        if (value.ok !== undefined)
            return value
    }
    return failure("failed", "unreadable reply")
}

function failure(code, message) {
    return { error: { code: code, message: message } }
}

function key(place) {
    return JSON.stringify([place.module, place.account, place.conversation])
}

function title(listed) {
    return clean((listed.mark && listed.mark.name) || listed.conversation.name
                 || listed.place.conversation)
}

function matches(listed, query) {
    var q = query.trim().toLowerCase()
    if (q === "")
        return true
    return [title(listed), listed.conversation.name, listed.conversation.preview, listed.protocol]
        .some(function (s) { return String(s || "").toLowerCase().indexOf(q) >= 0 })
}

function time(ms, now) {
    var then = new Date(ms), today = new Date(now)
    if (then.toDateString() === today.toDateString())
        return Qt.formatDateTime(then, "hh:mm")
    if (now - ms < 6 * 86400000 && ms < now)
        return Qt.formatDateTime(then, "ddd hh:mm")
    return Qt.formatDateTime(then, then.getFullYear() === today.getFullYear() ? "d MMM" : "d MMM yyyy")
}

function sentLabel(sent) {
    if (!sent)
        return ""
    switch (sent.type) {
    case "queued": return "Waiting to send"
    case "handed_off": return "Handed to the network, no confirmation"
    case "accepted": return "Sent"
    case "delivered": return "Delivered"
    case "failed": return sent.value && sent.value.retry ? "Not sent" : "Not sent, cannot be retried"
    }
    return "Unknown send state"
}

// What a body says when it is not text.
function bodyNote(body) {
    switch (body.type) {
    case "text": return ""
    case "media": return "Attachment (" + clean(body.value.kind) + "): " + clean(body.value.name)
                         + "\nAttachments cannot be shown yet."
    case "notice": return clean(body.value)
    case "deleted": return "Message deleted"
    case "locked": return "Encrypted message that this device cannot read"
    case "unsupported": return "Cannot be shown here: " + clean(body.value)
    }
    return "A kind of message this version does not know"
}

function preview(body) {
    var text = body.type === "text" ? body.value.plain : bodyNote(body)
    return clean(text).slice(0, 120)
}

// Basecamp hides a tab by moving it out of the window, up and to the left, and it stays `visible`.
// `at` is the view's position on the screen.
function onScreen(at, window, view) {
    return !(at.x + view.width <= window.x && at.y + view.height <= window.y)
}

// Makes a ListModel of {key, json} rows match `items`, touching only what differs, so that a
// view keeps its delegates and its place.
function sync(model, items, keyOf) {
    var keys = items.map(keyOf)
    var wanted = {}
    keys.forEach(function (k) { wanted[k] = true })
    for (var j = model.count - 1; j >= 0; --j)
        if (!wanted[model.get(j).key])
            model.remove(j)
    for (var i = 0; i < items.length; ++i) {
        var json = JSON.stringify(items[i])
        if (i < model.count && model.get(i).key === keys[i]) {
            if (model.get(i).json !== json)
                model.setProperty(i, "json", json)
            continue
        }
        var at = -1
        for (var n = i + 1; n < model.count && at < 0; ++n)
            if (model.get(n).key === keys[i])
                at = n
        if (at < 0) {
            model.insert(i, { key: keys[i], json: json })
        } else {
            model.move(at, i, 1)
            model.setProperty(i, "json", json)
        }
    }
    if (model.count > items.length)
        model.remove(items.length, model.count - items.length)
}
