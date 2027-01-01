import QtCore
import QtQuick
import QtQuick.Dialogs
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
    // What the hub made of a picked file, as it is sent, or null.
    property var image: null
    // The name of a picture that was in the draft when the app closed, which only keeps the words.
    property string lost: ""
    // The name of a file that the hub is reading, or "".
    property string reading: ""
    property int _reads: 0
    readonly property bool sendsImages: {
        var listed = timeline.place ? store.index.byKey[Logic.key(timeline.place)] : null
        return !!account && account.sends_images && !(listed && listed.conversation.text_only)
    }
    readonly property bool sendable: editing !== "" ? field.text.trim() !== "" : reading === "" && (field.text.trim() !== "" || !!image)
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

    function pickImage() {
        stopEditing()
        picker.open()
    }

    // The path only: no app of Basecamp's reads files itself.
    function attach(path) {
        var k = shownKey, read = ++_reads
        reading = Logic.clean(path.split("/").pop())
        store.callSlow("open_image", [path], function (r) {
            if (read !== _reads)
                return
            reading = ""
            if (r.ok === undefined)
                return store.noticed("Couldn't attach it: " + Logic.clean(r.error.message))
            image = r.ok
            lost = ""
            _save()
            focusField()
        })
    }

    function detach() {
        _reads++
        reading = ""
        image = null
        lost = ""
        _save()
        focusField()
    }

    function submit() {
        var value = field.text.trim()
        if (!sendable || !enabled)
            return
        if (editing !== "") {
            var k = _editKey(editing), edits = store.edits
            store.act(timeline.place, { type: "edit", key: editing, text: value }, "Couldn't edit", function () { delete edits[k] })
            stopEditing()
        } else {
            var to = replyTo ? replyTo.key : null
            var picture = image
            replyTo = null
            image = null
            lost = ""
            field.text = ""
            // Changing the text saves, but a picture can be sent without any.
            _save()
            store.send(timeline, value, to, picture)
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
        store.setDraft(shownKey, field.text === "" && !replyTo && !image && lost === "" ? null
                                 : { text: field.text, replyTo: replyTo, image: image, lost: lost })
    }

    function _load() {
        var draft = store.drafts[shownKey]
        // Setting the text saves, so take the rest first.
        replyTo = draft ? draft.replyTo : null
        image = draft && draft.image || null
        lost = draft && draft.lost || ""
        field.text = draft ? draft.text : ""
        field.cursorPosition = field.length
    }

    function _switch() {
        _reads++
        reading = ""
        editing = ""
        shownKey = ""
        field.text = ""
        replyTo = null
        image = null
        lost = ""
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
            if (root.editing === "" && field.text === "" && !root.replyTo && !root.image)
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

    RowLayout {
        objectName: "attached"
        visible: root.editing === "" && (!!root.image || root.reading !== "" || root.lost !== "")
        Layout.fillWidth: true
        Layout.bottomMargin: Theme.spacing.tiny
        spacing: Theme.spacing.small
        Picture {
            visible: !!root.image
            pictures: root.store.pictures
            what: root.image ? { id: "draft:" + root.timeline + root._reads, image: root.image } : null
            size: root.image ? Qt.size(root.image.width, root.image.height) : Qt.size(0, 0)
            room: Qt.size(120, 90)
            name: attachedName.text
        }
        LogosText {
            id: attachedName
            objectName: "attachedName"
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth + 1
            elide: Text.ElideMiddle
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: root.reading !== "" ? "Reading " + root.reading + "…" : root.image ? Logic.clean(root.image.name)
                : root.lost !== "" ? Logic.clean(root.lost) + " wasn't kept. Attach it again to send it." : ""
        }
        LogosIconButton {
            objectName: "detach"
            flat: true
            size: 24
            iconSize: 14
            iconSource: LogosIcons.close
            Accessible.name: "Remove the picture"
            onClicked: root.detach()
        }
        Item { Layout.fillWidth: true }
    }

    FileDialog {
        id: picker
        title: "Choose a picture"
        currentFolder: StandardPaths.writableLocation(StandardPaths.PicturesLocation)
        nameFilters: ["Pictures (*.jpg *.jpeg *.png *.gif *.webp *.JPG *.JPEG *.PNG *.GIF *.WEBP)"]
        onAccepted: root.attach(Logic.path(selectedFile))
    }

    LogosText {
        objectName: "sendingAs"
        visible: root.severalAccounts && (field.text !== "" || !!root.image)
        Layout.fillWidth: true
        elide: Text.ElideMiddle
        color: Theme.palette.textTertiary
        font.pixelSize: 11
        text: "as " + root.speaker
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spacing.small

        LogosIconButton {
            objectName: "attachButton"
            visible: root.sendsImages && root.editing === ""
            Layout.alignment: Qt.AlignBottom
            flat: true
            size: 38
            iconSource: Icons.image
            iconColor: Theme.palette.textSubtle
            Accessible.name: "Send a picture"
            onClicked: root.pickImage()
            LogosToolTip { text: "Send a picture"; visible: parent.hovered }
        }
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
            enabled: root.sendable
            onClicked: root.submit()
        }
        LogosIconButton {
            visible: root.compact
            Layout.alignment: Qt.AlignBottom
            size: 38
            iconSource: root.editing !== "" ? LogosIcons.check : Icons.send
            iconColor: enabled ? Theme.palette.primary : Theme.palette.textTertiary
            Accessible.name: root.editing !== "" ? "Save" : "Send"
            enabled: root.sendable
            onClicked: root.submit()
        }
    }
}
