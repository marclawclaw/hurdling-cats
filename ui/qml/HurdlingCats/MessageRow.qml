import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

// One row of Logic.arrange: a message, or several events folded into one.
Item {
    id: root

    required property var store
    required property var timeline
    // Null shows the message without anything to do to it.
    property var menus: null
    required property var row
    property int margin: Theme.spacing.large
    // Left of what a message says, for the sender's avatar. 0 leaves the avatar out.
    property int gutter: 0
    // The keyboard is on this row.
    property bool focused: false

    readonly property var message: row.type === "message" ? row.message : null
    readonly property var body: message ? message.body : ({ type: "" })
    readonly property bool notice: body.type === "notice"
    readonly property var who: message && timeline.place ? Logic.person(message.sender, timeline.place.module, store.names)
                                                         : ({ name: "", address: "" })
    readonly property var face: message && timeline.place && row.first && !notice
                                ? Logic.personFace(message.sender, timeline.place.module, store.names) : null
    readonly property var sent: message ? Logic.sentLabel(message.sent, row.newestMine) : null
    property bool foldOpen: false

    signal quoteClicked(string key)

    function may(what) {
        return !!message && !!menus && message.can.indexOf(what) >= 0
    }

    // Who a quote is from, which only says an address.
    function quoted(address) {
        if (!address)
            return "Someone"
        var account = store.account(timeline.place)
        return Logic.person({ address: address, name: timeline.senders[address], me: !!account && account.address === address },
                            timeline.place.module, store.names).name
    }

    objectName: "message:" + row.key
    implicitHeight: column.implicitHeight + column.anchors.topMargin + 2

    Rectangle {
        anchors.fill: parent
        anchors.topMargin: lines.visible ? lines.height + column.anchors.topMargin : 0
        anchors.leftMargin: Theme.spacing.tiny
        anchors.rightMargin: Theme.spacing.tiny
        radius: Theme.spacing.radiusSmall
        color: root.timeline.marked === root.row.key ? Theme.palette.surfaceInteractiveHover
               : hover.hovered && root.menus && !root.notice || root.menus && root.menus.openKey === root.row.key
               ? Theme.palette.overlayLight : "transparent"
        border.width: root.focused ? Theme.size.focusWidth : 0
        border.color: Theme.palette.focus
    }

    HoverHandler { id: hover }
    TapHandler {
        enabled: !!root.menus && !!root.message && !root.notice
        acceptedButtons: Qt.RightButton
        onTapped: function (point) { root.menus.show(root.message, root, point.position) }
    }
    TapHandler {
        enabled: !!root.menus && !!root.message && !root.notice
        acceptedDevices: PointerDevice.TouchScreen
        onLongPressed: root.menus.show(root.message, root, point.position)
    }

    Loader {
        active: !!root.face && root.gutter > 0
        x: root.margin
        y: column.y + sender.y + 2
        sourceComponent: Avatar { objectName: "senderAvatar"; face: root.face; size: 28 }
    }

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: root.margin
        anchors.rightMargin: root.margin
        anchors.topMargin: root.row.first && !root.notice ? 10 : 2
        spacing: 3

        // What starts here: a day, or what is new.
        Loader {
            id: lines
            active: root.row.day !== "" || root.row.isNew
            visible: active
            Layout.fillWidth: true
            Layout.bottomMargin: 6
            sourceComponent: ColumnLayout {
                spacing: 6
                component Ruled: RowLayout {
                    id: ruled
                    default property alias words: words.data
                    property color color
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: ruled.color }
                    Item { id: words; implicitWidth: children[0].implicitWidth; implicitHeight: children[0].implicitHeight }
                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: ruled.color }
                }
                Ruled {
                    visible: root.row.day !== ""
                    Layout.topMargin: 6
                    color: Theme.palette.borderSubtle
                    LogosText {
                        objectName: "dayLine"
                        text: root.row.day
                        color: Theme.palette.textSecondary
                        font.pixelSize: 11
                        font.weight: Theme.typography.weightMedium
                    }
                }
                Ruled {
                    objectName: "newLine"
                    visible: root.row.isNew
                    color: Theme.palette.accentOrange
                    LogosText {
                        text: "New"
                        color: Theme.palette.accentOrange
                        font.pixelSize: 11
                        font.weight: Theme.typography.weightBold
                    }
                }
            }
        }

        LogosText {
            objectName: "noticeText"
            visible: root.notice
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            color: Theme.palette.textTertiary
            font.pixelSize: Theme.typography.secondaryText
            text: root.notice ? Logic.clean(root.body.value) : ""
        }

        // Several events, or messages that can't be read.
        Loader {
            Layout.fillWidth: true
            active: !root.message
            visible: active
            sourceComponent: ColumnLayout {
                width: parent.width
                spacing: 3
                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spacing.small
                    Item { Layout.fillWidth: true }
                    Loader {
                        active: root.row.type === "locked"
                        visible: active
                        sourceComponent: Glyph { name: Logic.bodyIcon({ type: "locked" }); color: Theme.palette.textSecondary }
                    }
                    LogosText {
                        objectName: "foldText"
                        visible: root.row.type === "locked"
                        Layout.fillWidth: true
                        Layout.maximumWidth: implicitWidth + 1
                        wrapMode: Text.Wrap
                        color: Theme.palette.textSecondary
                        font.pixelSize: Theme.typography.secondaryText
                        font.italic: true
                        text: (root.row.messages || []).length + " messages this device can't read"
                    }
                    LogosLink {
                        readonly property var adapter: root.timeline.place ? root.store.adapter(root.timeline.place.module) : null
                        visible: root.row.type === "events" || !!adapter
                        objectName: "foldLink"
                        underline: false
                        labelItem.font.pixelSize: Theme.typography.secondaryText
                        linkColor: root.row.type === "events" ? Theme.palette.textTertiary : Theme.palette.primary
                        text: root.row.type === "events" ? root.row.messages.length + " events" + (root.foldOpen ? ", hide" : "")
                                                         : adapter ? "Open " + Logic.clean(adapter.info.protocol) + " settings" : ""
                        onActivated: root.row.type === "events" ? root.foldOpen = !root.foldOpen
                                                                : root.store.launch(adapter.info.settings_app)
                    }
                    Item { Layout.fillWidth: true }
                }
                Repeater {
                    model: root.foldOpen ? root.row.messages : []
                    LogosText {
                        required property var modelData
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.Wrap
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        text: Logic.clock(modelData.timestamp_ms) + "  " + Logic.clean(modelData.body.value)
                    }
                }
            }
        }

        // People pick their own names, so the address is beside those.
        RowLayout {
            id: sender
            visible: !!root.row.first && !root.notice
            Layout.fillWidth: true
            Layout.leftMargin: root.gutter
            spacing: Theme.spacing.small
            LogosText {
                objectName: "sender"
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth + 1
                Layout.minimumWidth: Math.min(implicitWidth, 60)
                text: root.who.name
                elide: Text.ElideRight
                font.weight: Theme.typography.weightBold
                color: root.face ? Tints.of(root.face.tint) : Theme.palette.text
            }
            VerifiedMark {
                objectName: "senderVerified"
                visible: !!root.message && !!root.timeline.place && !root.message.sender.me
                         && root.store.isVerified(root.timeline.place.module, root.message.sender.address)
            }
            LogosText {
                objectName: "senderAddress"
                visible: text !== ""
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth + 1
                text: root.who.address
                elide: Text.ElideMiddle
                color: Theme.palette.textTertiary
                font.pixelSize: 11
                HoverHandler { id: overAddress }
                Loader {
                    active: overAddress.hovered
                    sourceComponent: LogosToolTip {
                        text: root.message ? Logic.clean(root.message.sender.address) : ""
                        visible: text !== root.who.address
                    }
                }
            }
            Item { Layout.fillWidth: true; Layout.minimumWidth: 0 }
            LogosText {
                text: root.message ? Logic.clock(root.message.timestamp_ms) : ""
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
        }

        Loader {
            active: !!root.message && !!root.message.reply_to
            visible: active
            Layout.fillWidth: true
            Layout.leftMargin: root.gutter
            Layout.maximumWidth: 560
            sourceComponent: Rectangle {
                objectName: "quote"
                implicitHeight: quote.implicitHeight + 8
                color: Theme.palette.backgroundMuted
                radius: Theme.spacing.radiusTiny
                Rectangle {
                    width: 2
                    height: parent.height
                    color: Theme.palette.borderTertiary
                }
                LogosText {
                    id: quote
                    objectName: "quoteText"
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.leftMargin: 10
                    anchors.rightMargin: 6
                    elide: Text.ElideRight
                    color: Theme.palette.textSecondary
                    font.pixelSize: Theme.typography.secondaryText
                    text: {
                        var q = root.message ? root.message.reply_to : null
                        if (!q)
                            return ""
                        if (!q.preview && !q.sender)
                            return "Reply to a message that isn't available"
                        return root.quoted(q.sender) + ": " + Logic.clean(q.preview || "not available")
                    }
                }
                HoverHandler { cursorShape: Qt.PointingHandCursor }
                TapHandler {
                    onTapped: if (root.message.reply_to && root.message.reply_to.key)
                                  root.quoteClicked(root.message.reply_to.key)
                }
            }
        }

        Loader {
            active: Logic.hasPicture(root.body)
            visible: active
            Layout.leftMargin: root.gutter
            sourceComponent: Picture {
                pictures: root.store.pictures
                what: root.timeline.place ? Logic.pictureOf(root.timeline.place, root.message) : null
                size: Qt.size(root.body.value.image.width, root.body.value.image.height)
                room: Qt.size(Math.max(24, Math.min(360, column.width - root.gutter)), 280)
                name: Logic.clean(root.body.value.name)
                clickable: true
                onClicked: root.store.viewing = { place: root.timeline.place, message: root.message }
            }
        }

        Loader {
            active: Logic.hasFile(root.body) && !!root.timeline.place
            visible: active
            Layout.leftMargin: root.gutter
            sourceComponent: FileCard {
                width: Math.min(implicitWidth, column.width - root.gutter)
                sounds: root.store.sounds
                soundId: JSON.stringify([Logic.key(root.timeline.place), root.message.key])
                what: ({ place: root.timeline.place, key: root.message.key })
                name: root.body.value.name
                bytes: root.body.value.file.bytes
                duration: root.body.value.file.duration_ms
                savable: !!root.menus
                onSaveRequested: root.store.saving = { place: root.timeline.place, message: root.message }
            }
        }

        // Formatted text is shown as its plain form. Nothing from the network is rich text or a link.
        TextEdit {
            objectName: "text"
            visible: Logic.said(root.body) !== ""
            Layout.fillWidth: true
            Layout.leftMargin: root.gutter
            text: Logic.cut(Logic.said(root.body))
            textFormat: TextEdit.PlainText
            wrapMode: TextEdit.Wrap
            readOnly: true
            selectByMouse: true
            persistentSelection: false
            activeFocusOnTab: false
            color: Theme.palette.text
            selectionColor: Theme.palette.primaryPressed
            font.family: Theme.typography.publicSans
            font.pixelSize: Theme.typography.primaryText
        }

        Loader {
            active: !!root.message && !root.notice && root.body.type !== "text" && !Logic.hasPicture(root.body) && !Logic.hasFile(root.body)
            visible: active
            Layout.fillWidth: true
            Layout.leftMargin: root.gutter
            sourceComponent: RowLayout {
                spacing: 6
                Glyph {
                    objectName: "bodyIcon"
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 2
                    name: Logic.bodyIcon(root.body)
                    size: 14
                    color: Theme.palette.textSecondary
                }
                LogosText {
                    objectName: "bodyNote"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font.italic: true
                    color: Theme.palette.textSecondary
                    text: Logic.cut(Logic.bodyNote(root.body))
                }
            }
        }

        Flow {
            visible: !!root.message && root.message.reactions.length > 0
            Layout.fillWidth: true
            Layout.leftMargin: root.gutter
            spacing: Theme.spacing.tiny
            Repeater {
                model: root.message ? root.message.reactions : []
                Rectangle {
                    required property var modelData
                    objectName: "reaction"
                    width: reaction.implicitWidth + 14
                    height: reaction.implicitHeight + 6
                    radius: height / 2
                    color: modelData.mine ? Theme.colors.getColor(Theme.palette.accentOrange, 0.25)
                                          : Theme.palette.surface
                    border.width: modelData.mine ? 1 : 0
                    border.color: Theme.palette.accentOrange
                    LogosText {
                        id: reaction
                        anchors.centerIn: parent
                        text: Logic.clean(modelData.emoji).slice(0, 16) + " " + modelData.count
                        font.pixelSize: Theme.typography.secondaryText
                    }
                    HoverHandler { cursorShape: root.may("react") ? Qt.PointingHandCursor : Qt.ArrowCursor }
                    TapHandler {
                        enabled: root.may("react")
                        onTapped: root.menus.react(root.message, modelData.emoji, !modelData.mine)
                    }
                }
            }
        }

        Loader {
            active: !!root.menus && !!root.message && !!root.message.thread
            visible: active
            Layout.leftMargin: root.gutter
            sourceComponent: RowLayout {
                id: threadRow
                readonly property var thread: root.message ? root.message.thread : null
                spacing: Theme.spacing.small
                LogosIcon {
                    Layout.preferredWidth: 14
                    Layout.preferredHeight: 14
                    source: Icons.thread
                    color: Theme.palette.textSecondary
                }
                LogosLink {
                    objectName: "threadLine"
                    underline: false
                    labelItem.font.pixelSize: Theme.typography.secondaryText
                    text: threadRow.thread ? Logic.threadLine(threadRow.thread, root.store.now) : ""
                    onActivated: root.store.openThread(root.message)
                }
                LogosText {
                    visible: text !== ""
                    text: threadRow.thread && threadRow.thread.unread ? Logic.count(threadRow.thread.unread) + " new" : ""
                    font.pixelSize: Theme.typography.secondaryText
                    font.weight: Theme.typography.weightBold
                }
            }
        }

        RowLayout {
            id: stateLine
            // A message on its way says so only once that takes a while.
            property bool late: false
            readonly property bool queued: !!root.message && !!root.message.sent && root.message.sent.type === "queued"
            readonly property string says: !root.sent || queued && !late ? "" : root.sent.text
            visible: !!root.message && !root.notice && (root.message.edited || says !== "")
            Layout.leftMargin: root.gutter
            spacing: Theme.spacing.small
            Timer { running: stateLine.queued && !stateLine.late; interval: 2000; onTriggered: stateLine.late = true }
            LogosText {
                visible: !!root.message && root.message.edited
                text: "Edited"
                color: Theme.palette.textTertiary
                font.pixelSize: 11
            }
            Loader {
                active: stateLine.says !== ""
                visible: active
                Layout.rightMargin: -4
                sourceComponent: Glyph {
                    objectName: "sentIcon"
                    name: root.sent ? root.sent.icon : ""
                    color: name === "checks" ? Theme.palette.success : sentState.color
                }
            }
            LogosText {
                id: sentState
                objectName: "sentState"
                visible: text !== ""
                text: stateLine.says
                color: root.sent && root.sent.error ? Theme.palette.error : Theme.palette.textTertiary
                font.pixelSize: 11
            }
            Loader {
                active: !!root.sent && root.sent.info
                visible: active
                sourceComponent: LogosInfoButton {
                    title: "Did it arrive?"
                    text: "Hurdling Cats hasn't heard that it arrived. Some networks and apps never say. If it matters, ask for a reply."
                }
            }
            Loader {
                active: !!root.sent && root.sent.retry && !!root.menus
                visible: active
                sourceComponent: LogosLink {
                    objectName: "retry"
                    text: "Send again"
                    labelItem.font.pixelSize: 11
                    onActivated: root.store.act(root.timeline.place, { type: "retry", key: root.message.key }, "Couldn't send it again")
                }
            }
        }
    }

    // Over the row, so that showing it moves nothing.
    Loader {
        id: tools
        active: !!root.menus && !!root.message && !root.notice
                && (hover.hovered || root.focused || root.menus.openKey === root.message.key)
        anchors.right: parent.right
        anchors.rightMargin: root.margin
        y: (lines.visible ? lines.height : 0) + column.anchors.topMargin - 6
        sourceComponent: Rectangle {
            objectName: "messageTools"
            width: actions.implicitWidth + 4
            height: actions.implicitHeight + 4
            radius: Theme.spacing.radiusLarge
            color: Theme.palette.backgroundSecondary
            border.width: 1
            border.color: Theme.palette.border

            component Tool: LogosIconButton {
                property string tip: ""
                flat: true
                size: 26
                iconSize: 16
                iconColor: isActive ? Theme.palette.text : Theme.palette.textSubtle
                focusPolicy: Qt.NoFocus
                activeFocusOnTab: false
                Accessible.name: tip
                LogosToolTip { text: parent.tip; visible: parent.hovered }
            }

            Row {
                id: actions
                anchors.centerIn: parent
                LogosText {
                    visible: !root.row.first
                    anchors.verticalCenter: parent.verticalCenter
                    leftPadding: 6
                    rightPadding: 6
                    text: Logic.clock(root.message.timestamp_ms)
                    color: Theme.palette.textTertiary
                    font.pixelSize: 11
                }
                Tool {
                    id: reactTool
                    objectName: "react"
                    visible: root.may("react")
                    tip: "React"
                    iconSource: Icons.react
                    onClicked: root.menus.showEmojis(root.message, reactTool)
                }
                Tool {
                    objectName: "reply"
                    visible: root.may("reply")
                    tip: "Reply"
                    iconSource: Icons.reply
                    onClicked: root.menus.replyRequested(root.message)
                }
                Tool {
                    objectName: "thread"
                    visible: root.may("thread")
                    tip: "Reply in thread"
                    iconSource: Icons.thread
                    onClicked: root.store.openThread(root.message)
                }
                Tool {
                    id: moreTool
                    objectName: "messageMore"
                    tip: "More"
                    iconSource: LogosIcons.more
                    onClicked: root.menus.show(root.message, moreTool, null)
                }
            }
        }
    }
}
