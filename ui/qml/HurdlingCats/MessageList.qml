import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// A timeline on screen: the newest message at the bottom, and what we sent that the adapter hasn't shown yet.
Item {
    id: root

    required property var store
    required property var timeline
    property int margin: Theme.spacing.large
    // Room for avatars, where the messages can spare it.
    readonly property int gutter: width < 420 ? 0 : 28 + 10
    // What to say with no messages, and a chat to link to before the first one: {text, open}.
    property string emptyText: "No messages yet"
    property string startText: "Start of the chat"
    property var before: null

    // What lies before the first message shown.
    readonly property string olderNote:
        !timeline.loaded ? "" : timeline.older === "gone" ? "Older messages are no longer available."
        : timeline.older === "start" ? startText : ""

    signal replyRequested(var message)
    signal editRequested(var message)
    signal deleteRequested(var message, var place)
    signal infoRequested(var message)
    signal leaving()

    function toBottom() {
        list.cancelFlick()
        list.aim = ""
        list.stick = true
        list.positionViewAtBeginning()
    }

    function focusNewest() {
        list.currentIndex = -1
        list.forceActiveFocus()
    }

    readonly property bool atBottom: list.stick

    MessageMenus {
        id: rowMenus
        store: root.store
        timeline: root.timeline
        onReplyRequested: function (message) { root.replyRequested(message) }
        onEditRequested: function (message) { root.editRequested(message) }
        onDeleteRequested: function (message, place) { root.deleteRequested(message, place) }
        onInfoRequested: function (message) { root.infoRequested(message) }
    }

    ListView {
        id: list
        objectName: "messageList"
        anchors.fill: parent
        clip: true
        // Index 0 is the newest, at the bottom, so loading older ones moves nothing.
        verticalLayoutDirection: ListView.BottomToTop
        boundsBehavior: Flickable.StopAtBounds
        model: root.timeline.rows
        cacheBuffer: 200
        currentIndex: -1
        highlightFollowsCurrentItem: false
        keyNavigationEnabled: false
        activeFocusOnTab: true
        LogosScrollBar.vertical: LogosScrollBar { id: bar }

        // Stays on the newest message until the person scrolls away: rows get their height
        // late, and ListView alone drifts off the end when they do.
        property bool stick: true
        // The message to keep a quarter down the pane, for the same reason, until the person scrolls.
        property string aim: ""

        function moved() {
            aim = ""
            stick = atYEnd || contentHeight <= height
        }
        function settle() {
            if (!moving && aim !== "")
                take()
            else if (!moving && stick)
                positionViewAtBeginning()
            // Near the top, or with room to spare, ask for more.
            if (visible && height > 0 && count && aim === "" && (contentHeight <= height || (!stick && contentY - originY < 200)))
                root.timeline.loadOlder()
            report()
        }
        function indexOf(key) {
            for (var i = 0; i < count; ++i) {
                var row = model.get(i)
                if (row.key === key || row.key.indexOf("fold:") === 0
                        && JSON.parse(row.json).messages.some(function (m) { return m.key === key }))
                    return i
            }
            return -1
        }
        function take() {
            var i = indexOf(aim)
            if (i < 0)
                return moved()
            // Already there: moving anyway would call this again, for ever.
            var item = itemAtIndex(i)
            var end = originY + contentHeight - height
            if (item && Math.abs(contentY - Math.min(end, Math.max(originY, item.y - height / 4))) < 1) {
                stick = atYEnd
                return
            }
            positionViewAtIndex(i, ListView.Center)
            forceLayout()
            item = itemAtIndex(i)
            if (!item)
                return
            contentY = item.y - height / 4
            if (atYEnd || contentY > originY + contentHeight - height) {
                positionViewAtBeginning()
                stick = true
            } else {
                stick = false
                if (contentY < originY)
                    positionViewAtIndex(i, ListView.Beginning)
            }
        }
        function aimAt(key) {
            cancelFlick()
            aim = key
            stick = false
            settle()
        }
        // Which message is the newest on screen.
        function report() {
            var i = !visible || height <= 0 || !count ? -1 : stick ? 0 : -1
            for (var up = 1; i < 0 && visible && count && up < height; up += 8)
                i = indexAt(root.margin, contentY + height - up)
            root.timeline.newestShown = i < 0 ? "" : JSON.parse(model.get(i).json).last
            var top = -1
            for (var down = 1; i >= 0 && top < 0 && down < height; down += 8)
                top = indexAt(root.margin, contentY + down)
            var oldest = top < 0 ? null : JSON.parse(model.get(top).json)
            root.timeline.oldestShown = !oldest ? "" : oldest.messages ? oldest.messages[0].key : oldest.key
        }
        function move(by) {
            var i = Math.max(-1, Math.min(count - 1, currentIndex + by))
            if (i < 0)
                return root.leaving()
            currentIndex = i
            aim = ""
            positionViewAtIndex(i, ListView.Contain)
            stick = i === 0 || atYEnd
            Qt.callLater(settle)
        }

        onContentYChanged: {
            if (moving || bar.pressed)
                moved()
            if (!stick)
                Qt.callLater(settle)
        }
        onMovementEnded: moved()
        onContentHeightChanged: Qt.callLater(settle)
        onHeightChanged: Qt.callLater(settle)
        onCountChanged: Qt.callLater(settle)
        onVisibleChanged: Qt.callLater(settle)

        Connections {
            target: root.timeline
            function onKeyChanged() {
                list.aim = ""
                list.stick = true
                list.currentIndex = -1
            }
            function onOpened() {
                if (root.timeline.newFrom !== "")
                    list.aimAt(root.timeline.newFrom)
                Qt.callLater(list.settle)
            }
            function onFirstNewFound() { list.aimAt(root.timeline.newFrom) }
            function onReached(key) { list.aimAt(key) }
            function onSending() { root.toBottom() }
            // The rows may be the same ones with a newer last message.
            function onMessagesChanged() { Qt.callLater(list.settle) }
        }

        onActiveFocusChanged: if (activeFocus && currentIndex < 0 && count)
            currentIndex = Math.max(0, indexAt(root.margin, contentY + height - 12))
        Keys.onPressed: function (event) {
            var row = currentIndex >= 0 && currentIndex < count ? JSON.parse(model.get(currentIndex).json) : null
            var m = row && row.type === "message" && row.message.body.type !== "notice" ? row.message : null
            var may = function (what) { return !!m && m.can.indexOf(what) >= 0 }
            var text = !!m && m.body.type === "text"
            var words = m ? Logic.said(m.body) : ""
            if (event.modifiers & ~(Qt.KeypadModifier | Qt.ShiftModifier))
                return
            switch (event.key) {
            case Qt.Key_Up: move(1); break
            case Qt.Key_Down: move(-1); break
            case Qt.Key_Escape: root.leaving(); break
            case Qt.Key_R: if (may("reply")) root.replyRequested(m); break
            case Qt.Key_T: if (may("thread")) root.store.openThread(m); break
            case Qt.Key_E: if (may("edit") && text) root.editRequested(m); break
            case Qt.Key_Delete: if (may("delete")) root.deleteRequested(m, root.timeline.place); break
            case Qt.Key_C: if (words) rowMenus.copy(words); break
            case Qt.Key_Return:
            case Qt.Key_Enter:
            case Qt.Key_Space:
                if (m && Logic.hasPicture(m.body))
                    root.store.viewing = { place: root.timeline.place, message: m }
                else if (m && Logic.isVoice(m.body))
                    root.store.sounds.toggle(JSON.stringify([Logic.key(root.timeline.place), m.key]), { place: root.timeline.place, key: m.key })
                else if (m && Logic.hasFile(m.body))
                    root.store.save(root.timeline.place, m)
                break
            case Qt.Key_Menu: if (m) rowMenus.show(m, currentItem, null); break
            default: return
            }
            event.accepted = true
        }

        delegate: MessageRow {
            required property int index
            required property string key
            required property string json
            width: ListView.view.width
            height: implicitHeight
            store: root.store
            timeline: root.timeline
            menus: rowMenus
            row: JSON.parse(json)
            margin: root.margin
            gutter: root.gutter
            focused: list.activeFocus && list.currentIndex === index
            onQuoteClicked: function (key) { if (list.indexOf(key) >= 0) list.aimAt(key) }
        }

        // At the bottom: what we sent and the adapter has not shown yet.
        header: Column {
            width: list.width
            bottomPadding: Theme.spacing.small
            Repeater {
                model: root.timeline.pending
                delegate: ColumnLayout {
                    id: pending
                    required property var modelData
                    readonly property bool failed: modelData.state === "failed"
                    property bool late: false
                    objectName: "pending"
                    x: root.margin + root.gutter
                    width: list.width - 2 * root.margin - root.gutter
                    spacing: 3
                    Timer { running: true; interval: 2000; onTriggered: pending.late = true }
                    Loader {
                        readonly property var image: pending.modelData.attached
                        active: Logic.isPicture(image)
                        visible: active
                        Layout.topMargin: 4
                        sourceComponent: Picture {
                            pictures: root.store.pictures
                            what: ({ id: "sending:" + pending.modelData.request, image: parent.image })
                            size: Qt.size(parent.image.width, parent.image.height)
                            room: Qt.size(Math.min(360, pending.width), 280)
                            name: parent.image.name
                            opacity: 0.6
                        }
                    }
                    Loader {
                        readonly property var file: pending.modelData.attached
                        active: !!file && !Logic.isPicture(file)
                        visible: active
                        Layout.topMargin: 4
                        sourceComponent: FileCard {
                            sounds: root.store.sounds
                            soundId: "sending:" + pending.modelData.request
                            what: parent.file
                            name: parent.file.name
                            bytes: Logic.bytesOf(parent.file.data)
                            duration: parent.file.duration_ms
                            opacity: 0.6
                        }
                    }
                    LogosText {
                        visible: text !== ""
                        Layout.fillWidth: true
                        Layout.topMargin: 4
                        text: Logic.cut(pending.modelData.text)
                        wrapMode: Text.Wrap
                        color: Theme.palette.textSecondary
                    }
                    RowLayout {
                        visible: pendingState.text !== ""
                        spacing: 4
                        Glyph {
                            Layout.alignment: Qt.AlignTop
                            Layout.topMargin: 1
                            name: pending.failed ? "warning" : "clock"
                            color: pendingState.color
                        }
                        LogosText {
                            id: pendingState
                            objectName: "pendingState"
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            font.pixelSize: 11
                            color: pending.failed ? Theme.palette.error : Theme.palette.textTertiary
                            text: pending.failed
                                  ? pending.modelData.note + Logic.lostNote(pending.modelData) + (root.store.mayDuplicate(pending.modelData)
                                        ? " The protocol restarted since, so sending again may repeat it." : "")
                                  : pending.modelData.state === "waiting" ? "No answer yet, trying again…"
                                  : pending.late ? "Sending…" : ""
                        }
                    }
                    RowLayout {
                        visible: pending.failed
                        spacing: Theme.spacing.medium
                        LogosLink {
                            objectName: "sendAgain"
                            visible: pending.modelData.text !== "" || !!pending.modelData.attached
                            text: "Send again"
                            onActivated: root.store.sendAgain(pending.modelData)
                        }
                        LogosLink {
                            objectName: "discard"
                            text: "Discard"
                            linkColor: Theme.palette.textSecondary
                            onActivated: root.store.discard(pending.modelData)
                        }
                    }
                }
            }
        }

        // At the top: what lies before the first message.
        footer: Item {
            visible: list.count > 0
            width: list.width
            height: !visible ? 0 : root.timeline.older === "more" || root.olderNote !== "" ? 56 : 8
            LogosSpinner {
                anchors.centerIn: parent
                width: 20
                height: 20
                visible: root.timeline.older === "more"
                running: visible && root.timeline.loadingOlder
                opacity: running ? 1 : 0
            }
            Beginning { anchors.centerIn: parent }
        }
    }

    component Beginning: ColumnLayout {
        width: parent ? parent.width - 2 * root.margin : 0
        spacing: Theme.spacing.tiny
        LogosText {
            objectName: "olderText"
            visible: text !== ""
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            text: root.olderNote
        }
        RowLayout {
            visible: !!root.before && root.olderNote !== ""
            Layout.alignment: Qt.AlignHCenter
            LogosText {
                objectName: "earlierChat"
                text: root.before ? root.before.text : ""
                color: Theme.palette.textTertiary
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosLink {
                objectName: "openEarlier"
                text: "Open"
                labelItem.font.pixelSize: Theme.typography.secondaryText
                onActivated: root.before.open()
            }
        }
    }

    // ListView leaves the footer where the last chat had it when there is nothing to show.
    ColumnLayout {
        anchors.centerIn: parent
        width: parent.width
        visible: list.count === 0 && root.timeline.pending.length === 0 && root.timeline.loaded
        spacing: Theme.spacing.small
        Glyph {
            visible: noMessages.visible && noMessages.text !== ""
            Layout.alignment: Qt.AlignHCenter
            name: "chat"
            size: 24
            color: Theme.palette.textSecondary
        }
        LogosText {
            id: noMessages
            objectName: "noMessages"
            visible: root.timeline.older !== "gone"
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            color: Theme.palette.textSecondary
            text: root.emptyText
        }
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: 48
            visible: root.timeline.older === "gone" || !!root.before
            Beginning { anchors.centerIn: parent }
        }
    }

    // The first load says nothing at first: most are over before a spinner could be seen.
    LogosSpinner {
        id: spinner
        property bool late: false
        readonly property bool waiting: !!root.timeline.place && !root.timeline.loaded && root.timeline.error === ""
        objectName: "loading"
        anchors.centerIn: parent
        visible: waiting && late
        running: visible
        onWaitingChanged: late = false
        Timer { running: spinner.waiting; interval: 300; onTriggered: spinner.late = true }
    }

    Rectangle {
        objectName: "farNew"
        visible: root.timeline.farNew > 0 || root.timeline.seeking || root.timeline.target !== ""
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: Theme.spacing.small
        width: far.implicitWidth + Theme.spacing.large * 2
        height: 32
        radius: 16
        color: Theme.palette.backgroundSecondary
        border.width: 1
        border.color: Theme.palette.border
        RowLayout {
            id: far
            anchors.centerIn: parent
            spacing: Theme.spacing.small
            LogosText {
                visible: root.timeline.farNew > 0
                text: root.timeline.farNew + " new ·"
                font.pixelSize: Theme.typography.secondaryText
            }
            LogosLink {
                objectName: "goToFirst"
                enabled: !root.timeline.seeking && root.timeline.target === ""
                text: enabled ? "Go to first" : "Loading…"
                onActivated: root.timeline.goToFirst()
            }
        }
    }

    LogosAbstractButton {
        id: jump
        objectName: "jumpButton"
        visible: !list.stick && !list.atYEnd && list.count > 0
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: Theme.spacing.medium
        implicitHeight: 32
        implicitWidth: Math.max(32, jumpRow.implicitWidth + 20)
        Accessible.name: root.timeline.newBelow ? root.timeline.newBelow + " new, go to the newest" : "Go to the newest message"
        onClicked: root.toBottom()
        background: Rectangle {
            radius: 16
            color: jump.hovered ? Theme.palette.surfaceInteractiveHover : Theme.palette.surface
            border.width: jump.visualFocus ? Theme.size.focusWidth : 1
            border.color: jump.visualFocus ? Theme.palette.focus : Theme.palette.border
        }
        contentItem: Item {
            Row {
                id: jumpRow
                anchors.centerIn: parent
                spacing: 6
                LogosText {
                    objectName: "newBelow"
                    visible: root.timeline.newBelow > 0
                    text: Logic.count(root.timeline.newBelow) + " new"
                    font.pixelSize: Theme.typography.secondaryText
                }
                LogosIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 14
                    height: 14
                    source: Icons.down
                }
            }
        }
    }
}
