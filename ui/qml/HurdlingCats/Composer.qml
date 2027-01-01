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
    // What the hub made of a picked file or a recording, as it is sent, or null.
    property var attached: null
    // The name of a picture or file that was in the draft when the app closed, which only keeps the words.
    property string lost: ""
    // The name of a file that the hub is reading, or "".
    property string reading: ""
    property int _reads: 0
    readonly property bool sendsImages: {
        var listed = store.index.byKey[Logic.key(timeline.place)]
        return !!account && account.sends_images && !(listed && listed.conversation.text_only)
    }
    // The largest file that can be sent here, in bytes. 0 if none can.
    readonly property int maxFile: {
        var listed = store.index.byKey[Logic.key(timeline.place)]
        return account && !(listed && listed.conversation.text_only) ? account.max_file || 0 : 0
    }
    readonly property bool records: store.sounds.recorder === root
    readonly property bool sendable: editing !== "" ? field.text.trim() !== "" : reading === "" && (field.text.trim() !== "" || !!attached)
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

    function pickFile() {
        stopEditing()
        picker.open()
    }

    // The path only: no app of Basecamp's reads files itself.
    function attach(path) {
        var k = shownKey, read = ++_reads
        reading = Logic.clean(path.split("/").pop())
        var picture = sendsImages && Logic.namesPicture(path)
        store.callSlow(picture ? "open_image" : "open_file", picture ? [path] : [path, maxFile], function (r) {
            if (read !== _reads)
                return
            reading = ""
            if (r.ok === undefined)
                return store.noticed("Couldn't attach it: " + Logic.clean(r.error.message))
            _take(r.ok)
        })
    }

    function _take(what) {
        attached = what
        lost = ""
        _save()
        focusField()
    }

    function record() {
        store.sounds.record(root, maxFile)
        recorder.forceActiveFocus()
    }

    function stopRecording() {
        store.sounds.discard(root)
        focusField()
    }

    // Ends the recording, to be listened to, or sent at once.
    function recorded(send) {
        var k = shownKey
        store.sounds.finish(root, maxFile, function (file) {
            // Another chat was opened meanwhile.
            if (k !== shownKey)
                return
            _take(file)
            if (send)
                submit()
        })
    }

    function detach() {
        _reads++
        reading = ""
        attached = null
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
            var what = attached
            replyTo = null
            attached = null
            lost = ""
            field.text = ""
            // Changing the text saves, but a file can be sent without any.
            _save()
            store.send(timeline, value, to, what)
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
        store.setDraft(shownKey, field.text === "" && !replyTo && !attached && lost === "" ? null
                                 : { text: field.text, replyTo: replyTo, attached: attached, lost: lost })
    }

    function _load() {
        var draft = store.drafts[shownKey]
        // Setting the text saves, so take the rest first.
        replyTo = draft ? draft.replyTo : null
        attached = draft && draft.attached || null
        lost = draft && draft.lost || ""
        field.text = draft ? draft.text : ""
        field.cursorPosition = field.length
    }

    function _switch() {
        store.sounds.discard(root)
        _reads++
        reading = ""
        editing = ""
        shownKey = ""
        field.text = ""
        replyTo = null
        attached = null
        lost = ""
        shownKey = timeline.key
        _load()
    }

    spacing: Theme.spacing.tiny
    Component.onCompleted: _switch()
    Component.onDestruction: store.sounds.discard(root)

    Connections {
        target: root.timeline
        function onKeyChanged() { root._switch() }
    }

    Connections {
        target: root.store
        // What is being typed stays.
        function onDraftsLoaded() {
            if (root.editing === "" && field.text === "" && !root.replyTo && !root.attached)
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
        visible: root.editing === "" && (!!root.attached || root.reading !== "" || root.lost !== "")
        Layout.fillWidth: true
        Layout.bottomMargin: Theme.spacing.tiny
        spacing: Theme.spacing.small
        Picture {
            readonly property var image: Logic.isPicture(root.attached) ? root.attached : null
            visible: !!image
            pictures: root.store.pictures
            what: image ? { id: "draft:" + root.timeline + root._reads, image: image } : null
            size: image ? Qt.size(image.width, image.height) : Qt.size(0, 0)
            room: Qt.size(120, 90)
            name: attachedName.text
        }
        Loader {
            readonly property var file: Logic.isPicture(root.attached) ? null : root.attached
            active: !!file
            visible: active
            sourceComponent: FileCard {
                sounds: root.store.sounds
                soundId: "draft:" + root.timeline + root._reads
                what: parent.file
                name: parent.file ? parent.file.name : ""
                bytes: parent.file ? Logic.bytesOf(parent.file.data) : 0
                duration: parent.file ? parent.file.duration_ms : null
            }
        }
        LogosText {
            id: attachedName
            objectName: "attachedName"
            visible: !root.attached || Logic.isPicture(root.attached)
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth + 1
            elide: Text.ElideMiddle
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: root.reading !== "" ? "Reading " + root.reading + "…" : root.attached ? Logic.clean(root.attached.name)
                : root.lost !== "" ? Logic.clean(root.lost) + " wasn't kept. Attach it again to send it." : ""
        }
        LogosIconButton {
            objectName: "detach"
            flat: true
            size: 24
            iconSize: 14
            iconSource: LogosIcons.close
            Accessible.name: "Remove it"
            onClicked: root.detach()
        }
        Item { Layout.fillWidth: true }
    }

    FileDialog {
        id: picker
        title: root.maxFile ? "Choose a picture, or a file of up to " + Logic.fileSize(root.maxFile) : "Choose a picture"
        currentFolder: StandardPaths.writableLocation(StandardPaths.PicturesLocation)
        nameFilters: (root.maxFile ? ["All files (*)"] : [])
                     .concat(root.sendsImages ? ["Pictures (*.jpg *.jpeg *.png *.gif *.webp *.JPG *.JPEG *.PNG *.GIF *.WEBP)"] : [])
        onAccepted: root.attach(Logic.path(selectedFile))
    }

    LogosText {
        objectName: "sendingAs"
        visible: root.severalAccounts && (field.text !== "" || !!root.attached)
        Layout.fillWidth: true
        elide: Text.ElideMiddle
        color: Theme.palette.textTertiary
        font.pixelSize: 11
        text: "as " + root.speaker
    }

    // In place of the field while it records.
    RowLayout {
        id: recorder
        readonly property var now: root.records ? root.store.sounds.recording : null
        objectName: "recorder"
        visible: root.records
        Layout.fillWidth: true
        Layout.preferredHeight: Theme.touch ? 44 : 38
        spacing: Theme.spacing.small
        Keys.onEscapePressed: root.stopRecording()
        Keys.onReturnPressed: root.recorded(true)
        Keys.onEnterPressed: root.recorded(true)
        // There is no room for more.
        onNowChanged: if (now && now.full) Qt.callLater(root.recorded, false)

        LogosIconButton {
            objectName: "discardRecording"
            flat: true
            size: 38
            iconSource: LogosIcons.close
            Accessible.name: "Discard the recording"
            onClicked: root.stopRecording()
            LogosToolTip { text: "Discard"; visible: parent.hovered }
        }
        Rectangle {
            Layout.preferredWidth: 10
            Layout.preferredHeight: 10
            radius: 5
            color: Theme.palette.error
        }
        LogosText {
            objectName: "recordedTime"
            text: recorder.now ? "Recording " + Logic.length(recorder.now.ms)
                                 + (recorder.now.most_ms ? " of " + Logic.length(recorder.now.most_ms) : "") : ""
        }
        // How loud it is, so that one sees that the microphone works.
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 4
            radius: 2
            color: Theme.palette.backgroundMuted
            Rectangle {
                objectName: "recordedLevel"
                // Speech is far below the loudest there is.
                width: parent.width * (recorder.now ? Math.sqrt(recorder.now.level / 100) : 0)
                height: parent.height
                radius: 2
                color: Theme.palette.primary
                Behavior on width { NumberAnimation { duration: 150 } }
            }
        }
        LogosIconButton {
            objectName: "stopRecording"
            size: 38
            iconSource: Icons.stop
            iconColor: Theme.palette.text
            Accessible.name: "Stop, and listen before sending"
            onClicked: root.recorded(false)
            LogosToolTip { text: "Stop, and listen before sending"; visible: parent.hovered }
        }
        LogosIconButton {
            objectName: "sendRecording"
            size: 38
            iconSource: Icons.send
            iconColor: Theme.palette.primary
            Accessible.name: "Send the recording"
            onClicked: root.recorded(true)
            LogosToolTip { text: "Send"; visible: parent.hovered }
        }
    }

    RowLayout {
        visible: !root.records
        Layout.fillWidth: true
        spacing: Theme.spacing.small

        LogosIconButton {
            readonly property string does: root.maxFile ? "Attach a picture or a file" : "Send a picture"
            objectName: "attachButton"
            visible: (root.sendsImages || root.maxFile > 0) && root.editing === ""
            Layout.alignment: Qt.AlignBottom
            flat: true
            size: 38
            iconSource: root.maxFile ? Icons.clip : Icons.image
            iconColor: Theme.palette.textSubtle
            Accessible.name: does
            onClicked: root.pickFile()
            LogosToolTip { text: parent.does; visible: parent.hovered }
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
        LogosIconButton {
            objectName: "recordButton"
            visible: root.maxFile > 0 && root.editing === "" && !root.attached && root.reading === ""
            Layout.alignment: Qt.AlignBottom
            flat: true
            size: 38
            iconSource: Icons.mic
            iconColor: Theme.palette.textSubtle
            Accessible.name: "Record a voice message"
            onClicked: root.record()
            LogosToolTip { text: "Record a voice message"; visible: parent.hovered }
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
