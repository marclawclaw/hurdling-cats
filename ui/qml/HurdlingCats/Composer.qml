import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

// Writes into a timeline. Keeps one draft for each. Editing a message leaves the draft alone.
ColumnLayout {
    id: root

    required property var store
    required property var timeline
    // What writing here does, such as "Message Alice".
    property string purpose: ""
    readonly property var account: store.account(timeline.place)
    readonly property bool severalAccounts: {
        var a = timeline.place ? store.adapter(timeline.place.module) : null
        return !!a && a.accounts.length > 1
    }
    readonly property string speaker: Logic.accountName(account)
    readonly property bool ctrlSends: store.ui.sendWith === "ctrl"
    property string shownKey: ""
    // {key, sender, preview}, and the key of the message being edited.
    property var replyTo: null
    property string editing: ""
    property alias text: field.text
    readonly property bool compact: width < 420

    // Shift+Tab: the keyboard goes to the messages.
    signal leftUp()

    function focusField() {
        field.forceActiveFocus()
    }

    function reply(message) {
        stopEditing()
        replyTo = { key: message.key, sender: Logic.person(message.sender, timeline.place.module, store.names).name,
                    preview: Logic.preview(message.body) }
        _save()
        focusField()
    }

    // What was typed over a message that is not saved yet, or could not be, is there again.
    function edit(message) {
        _save()
        var kept = store.edits[_editKey(message.key)]
        replyTo = null
        editing = message.key
        field.text = kept !== undefined ? kept : message.body.value.plain
        if (kept === undefined)
            delete store.edits[_editKey(message.key)]
        field.cursorPosition = field.length
        focusField()
    }

    function _editKey(k) {
        return JSON.stringify([shownKey, k])
    }

    function stopEditing() {
        if (editing === "")
            return
        editing = ""
        _load()
    }

    function cancel() {
        if (editing !== "") {
            delete store.edits[_editKey(editing)]
            stopEditing()
        } else {
            replyTo = null
            _save()
        }
    }

    function submit() {
        var value = field.text.trim()
        if (value === "" || !enabled)
            return
        if (editing !== "") {
            var k = _editKey(editing), edits = store.edits
            store.act(timeline.place, { type: "edit", key: editing, text: value }, "Couldn't edit", function () { delete edits[k] })
            stopEditing()
        } else {
            var to = replyTo ? replyTo.key : null
            replyTo = null
            field.text = ""
            store.send(timeline, value, to)
        }
    }

    function editLast() {
        var mine = timeline.messages.filter(function (m) { return m.sender.me && m.body.type === "text" }).pop()
        if (!mine || mine.can.indexOf("edit") < 0)
            return false
        edit(mine)
        return true
    }

    function _save() {
        if (shownKey === "")
            return
        if (editing !== "") {
            store.edits[_editKey(editing)] = field.text
            return
        }
        store.setDraft(shownKey, field.text === "" && !replyTo ? null : { text: field.text, replyTo: replyTo })
    }

    function _load() {
        var draft = store.drafts[shownKey]
        // Setting the text saves, so take the reply first.
        replyTo = draft ? draft.replyTo : null
        field.text = draft ? draft.text : ""
        field.cursorPosition = field.length
    }

    function _switch() {
        editing = ""
        shownKey = ""
        field.text = ""
        replyTo = null
        shownKey = timeline.key
        _load()
    }

    spacing: Theme.spacing.tiny
    Component.onCompleted: _switch()

    Connections {
        target: root.timeline
        function onKeyChanged() { root._switch() }
    }

    Connections {
        target: root.store
        // What is being typed stays.
        function onDraftsLoaded() {
            if (root.editing === "" && field.text === "" && !root.replyTo)
                root._load()
        }
    }

    RowLayout {
        objectName: "composerContext"
        visible: root.editing !== "" || !!root.replyTo
        Layout.fillWidth: true
        LogosText {
            Layout.fillWidth: true
            elide: Text.ElideRight
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: root.editing !== "" ? "Editing your message"
                : root.replyTo ? "Replying to " + root.replyTo.sender + ": " + root.replyTo.preview : ""
        }
        LogosIconButton {
            objectName: "cancelContext"
            flat: true
            size: 24
            iconSize: 14
            iconSource: LogosIcons.close
            Accessible.name: "Cancel"
            onClicked: root.cancel()
        }
    }

    LogosText {
        objectName: "sendingAs"
        visible: root.severalAccounts && field.text !== ""
        Layout.fillWidth: true
        elide: Text.ElideMiddle
        color: Theme.palette.textTertiary
        font.pixelSize: 11
        text: "as " + root.speaker
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small

        LogosScrollView {
            id: scroll
            Layout.fillWidth: true
            // One to five lines.
            Layout.preferredHeight: Math.min(Math.max(Theme.touch ? 44 : 38, field.implicitHeight), 104)

            LogosTextArea {
                id: field
                objectName: "messageField"
                verticalAlignment: TextEdit.AlignVCenter
                textFormat: TextEdit.PlainText
                Accessible.name: root.purpose
                onTextChanged: root._save()
                // Not its placeholderText, which would show a chat's name as rich text.
                LogosText {
                    x: field.leftPadding
                    width: field.width - field.leftPadding - field.rightPadding
                    height: field.height
                    verticalAlignment: Text.AlignVCenter
                    visible: field.length === 0 && field.preeditText === ""
                    elide: Text.ElideRight
                    color: field.placeholderTextColor
                    text: root.purpose + (root.speaker && !root.compact ? " as " + root.speaker : "")
                }
                Keys.onPressed: function (event) {
                    var enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter
                    if (enter && !(event.modifiers & Qt.ShiftModifier)
                            && root.ctrlSends === !!(event.modifiers & Qt.ControlModifier)) {
                        root.submit()
                    } else if (enter && event.modifiers & Qt.ControlModifier) {
                        // Would otherwise do nothing, or worse, look sent.
                        field.insert(field.cursorPosition, "\n")
                    } else if (event.key === Qt.Key_Escape && (root.editing !== "" || root.replyTo)) {
                        root.cancel()
                    } else if (event.key === Qt.Key_Backtab || event.key === Qt.Key_Tab && event.modifiers & Qt.ShiftModifier) {
                        root.leftUp()
                    } else if (event.key === Qt.Key_Tab) {
                        field.nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
                    } else if (event.key !== Qt.Key_Up || event.modifiers & ~Qt.KeypadModifier || field.text !== "" || !root.editLast()) {
                        return
                    }
                    event.accepted = true
                }
            }
        }
        LogosButton {
            objectName: "sendButton"
            visible: !root.compact
            Layout.alignment: Qt.AlignBottom
            Layout.preferredHeight: 38
            variant: LogosButton.Variant.Primary
            compact: true
            text: root.editing !== "" ? "Save" : "Send"
            enabled: field.text.trim() !== ""
            onClicked: root.submit()
        }
        LogosIconButton {
            visible: root.compact
            Layout.alignment: Qt.AlignBottom
            size: 38
            iconSource: root.editing !== "" ? LogosIcons.check : Icons.send
            iconColor: enabled ? Theme.palette.primary : Theme.palette.textTertiary
            Accessible.name: root.editing !== "" ? "Save" : "Send"
            enabled: field.text.trim() !== ""
            onClicked: root.submit()
        }
    }
}
