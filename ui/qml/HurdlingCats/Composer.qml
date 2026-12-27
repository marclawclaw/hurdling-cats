import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Keeps one draft per chat. Editing a message leaves the draft alone.
ColumnLayout {
    id: root

    required property var store
    readonly property var account: store.account(store.selected)
    property string shownKey: ""
    // {key, sender, preview}, and the key of the message being edited.
    property var replyTo: null
    property string editing: ""
    property alias text: field.text

    function reply(message) {
        stopEditing()
        replyTo = { key: message.key, sender: message.sender.address, preview: Logic.preview(message.body) }
        _save()
        field.forceActiveFocus()
    }

    function edit(message) {
        replyTo = null
        editing = message.key
        field.text = message.body.value.plain
        field.cursorPosition = field.length
        field.forceActiveFocus()
    }

    function stopEditing() {
        if (editing === "")
            return
        editing = ""
        _load()
    }

    function submit() {
        var value = field.text.trim()
        if (value === "" || !enabled)
            return
        if (editing !== "") {
            store.act({ type: "edit", key: editing, text: value }, "Could not edit")
            stopEditing()
        } else {
            var to = replyTo ? replyTo.key : null
            replyTo = null
            field.text = ""
            store.send(value, to)
        }
    }

    function _save() {
        if (shownKey !== "" && editing === "")
            store.drafts[shownKey] = { text: field.text, replyTo: replyTo }
    }

    function _load() {
        var draft = store.drafts[shownKey]
        replyTo = draft ? draft.replyTo : null
        field.text = draft ? draft.text : ""
        field.cursorPosition = field.length
    }

    function _switch() {
        editing = ""
        shownKey = store.selectedKey
        _load()
        if (shownKey !== "" && visible)
            field.forceActiveFocus()
    }

    spacing: Theme.spacing.tiny
    Component.onCompleted: _switch()

    Connections {
        target: root.store
        function onSelectedKeyChanged() { root._switch() }
    }

    RowLayout {
        objectName: "composerContext"
        visible: root.editing !== "" || !!root.replyTo
        Layout.fillWidth: true
        LogosText {
            Layout.fillWidth: true
            elide: Text.ElideRight
            color: Theme.palette.accentOrange
            font.pixelSize: Theme.typography.secondaryText
            text: root.editing !== "" ? "Editing your message"
                : root.replyTo ? "Replying to " + Logic.clean(root.replyTo.sender) + ": " + Logic.clean(root.replyTo.preview) : ""
        }
        LogosButton {
            text: "Cancel"
            compact: true
            onClicked: {
                if (root.editing !== "") {
                    root.stopEditing()
                } else {
                    root.replyTo = null
                    root._save()
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small

        LogosScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(Math.max(38, field.implicitHeight), 110)

            LogosTextArea {
                id: field
                objectName: "messageField"
                placeholderText: "Write a message"
                verticalAlignment: TextEdit.AlignVCenter
                textFormat: TextEdit.PlainText
                onTextChanged: root._save()
                Keys.onPressed: function (event) {
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                            && !(event.modifiers & Qt.ShiftModifier)) {
                        root.submit()
                        event.accepted = true
                    } else if (event.key === Qt.Key_Escape) {
                        root.stopEditing()
                        root.replyTo = null
                        root._save()
                        event.accepted = true
                    }
                }
            }
        }
        LogosButton {
            objectName: "sendButton"
            Layout.alignment: Qt.AlignBottom
            variant: LogosButton.Variant.Primary
            compact: true
            text: root.editing !== "" ? "Save" : "Send"
            enabled: field.text.trim() !== ""
            onClicked: root.submit()
        }
    }

    LogosText {
        objectName: "sendingAs"
        Layout.fillWidth: true
        elide: Text.ElideMiddle
        color: Theme.palette.textTertiary
        font.pixelSize: 11
        text: root.account ? "Sending as " + Logic.clean(root.account.address) : ""
    }
}
