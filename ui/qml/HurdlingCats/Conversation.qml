import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons
import Logos.Layouts

import "logic.js" as Logic

// The open chat: who it is with, its messages, and the way to answer.
Item {
    id: root

    required property var store
    property bool canGoBack: false
    readonly property var listed: store.current
    readonly property var titled: store.titled
    readonly property var chat: listed ? listed.conversation : null
    readonly property var adapter: store.selected ? store.adapter(store.selected.module) : null
    readonly property bool running: !!adapter && adapter.state === "running"
    readonly property var account: store.account(store.selected)
    readonly property string accountState: account ? account.state.type : ""
    readonly property string state_: chat ? chat.state.type : ""
    readonly property string why: chat && chat.state.value ? Logic.clean(chat.state.value) : ""
    readonly property string name: titled ? Logic.title(titled) : "New chat"
    readonly property string peer: titled && titled.conversation.kind === "direct" && titled.conversation.peer || ""
    readonly property bool unnamed: peer !== "" && !titled.mark.name
    readonly property bool waiting: !!store.waiting[store.selectedKey]
    readonly property int margin: Theme.windowClass(width) === "phone" ? Theme.spacing.large : Theme.spacing.xlarge
    readonly property bool writable: running && (state_ === "joined" || !chat)

    signal menuRequested(var listed, var item, var at)
    signal nameRequested(var listed)
    signal deleteRequested(var message, var place)
    signal infoRequested(var message, var place)

    function focusComposer() {
        if (composer.visible && composer.enabled)
            composer.focusField()
        else if (canGoBack)
            forceActiveFocus()
    }

    function toNewest() {
        messages.toBottom()
    }

    readonly property bool atBottom: messages.atBottom

    LogosStateView {
        anchors.fill: parent
        visible: !root.store.selected
        iconSource: Icons.chat
        title: "Select a chat"
        message: Theme.hasKeyboard ? "Ctrl+F to search" : ""
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !!root.store.selected
        spacing: 0

        LogosPageBar {
            id: bar
            objectName: "header"
            Layout.fillWidth: true
            Layout.preferredHeight: 56
            leftPadding: root.canGoBack ? Theme.spacing.tiny : root.margin
            rightPadding: Theme.spacing.small
            canGoBack: root.canGoBack
            onBackRequested: root.store.open(null)

            leading: Item {
                id: lead
                Layout.fillWidth: true
                implicitHeight: 42

                Loader {
                    id: avatar
                    anchors.verticalCenter: parent.verticalCenter
                    active: !!root.titled
                    sourceComponent: Avatar { objectName: "headerAvatar"; face: Logic.chatFace(root.titled) }
                }

                LogosAbstractButton {
                    id: titleButton
                    objectName: "titleButton"
                    x: second.x
                    width: Math.min(titleText.implicitWidth, second.width - (verified.visible ? verified.width + 6 : 0))
                    height: 22
                    Accessible.name: root.name + ", details"
                    onClicked: root.store.showPanel("details")
                    background: Rectangle {
                        color: "transparent"
                        radius: Theme.spacing.radiusTiny
                        border.width: titleButton.visualFocus ? Theme.size.focusWidth : 0
                        border.color: Theme.palette.focus
                    }
                    contentItem: LogosText {
                        id: titleText
                        objectName: "chatTitle"
                        text: root.name
                        elide: Text.ElideRight
                        font.pixelSize: 16
                        font.weight: Theme.typography.weightBold
                    }
                }

                VerifiedMark {
                    id: verified
                    objectName: "headerVerified"
                    anchors.left: titleButton.right
                    anchors.leftMargin: 6
                    anchors.verticalCenter: titleButton.verticalCenter
                    visible: root.peer !== "" && root.store.isVerified(root.titled.place.module, root.peer)
                    said: second.width >= 240
                }

                // Who can read this chat comes first, so that it stays in sight. The rest shows while it fits.
                Item {
                    id: second
                    anchors.left: avatar.right
                    anchors.leftMargin: avatar.active ? 10 : 0
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 20
                    readonly property var widths: [vanishing, address, nameLink, protocol, speaker].map(function (i) {
                        return i.wanted ? i.implicitWidth + separation : 0
                    })
                    readonly property int separation: 14
                    readonly property real room: width - security.implicitWidth
                    function fits(n) {
                        return widths.slice(0, n + 1).reduce(function (a, b) { return a + b }, 0) <= room
                    }

                    component Dot: LogosText {
                        width: second.separation
                        horizontalAlignment: Text.AlignHCenter
                        text: "·"
                        color: Theme.palette.textTertiary
                        font.pixelSize: Theme.typography.secondaryText
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    component Part: Row {
                        property bool wanted: true
                        property int place: 0
                        visible: wanted && second.fits(place)
                        height: second.height
                    }

                    Row {
                        height: parent.height
                        LogosText {
                            id: security
                            objectName: "security"
                            width: Math.min(implicitWidth, second.width)
                            anchors.verticalCenter: parent.verticalCenter
                            elide: Text.ElideRight
                            color: Theme.palette.textSecondary
                            font.pixelSize: Theme.typography.secondaryText
                            text: root.titled ? Logic.clean(root.titled.conversation.security) : ""
                        }
                        Part {
                            id: vanishing
                            place: 0
                            readonly property var set: root.titled && root.titled.conversation.disappearing || null
                            wanted: !!set && set.after_s > 0
                            Dot {}
                            Glyph {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "clock"
                                color: Theme.palette.textSecondary
                            }
                            LogosText {
                                objectName: "headerDisappearing"
                                leftPadding: 4
                                anchors.verticalCenter: parent.verticalCenter
                                text: vanishing.wanted ? Logic.span(vanishing.set.after_s) : ""
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                                HoverHandler { id: overVanishing }
                                LogosToolTip {
                                    text: "New messages disappear " + parent.text + " after they're read"
                                    visible: overVanishing.hovered
                                    placement: 7
                                }
                            }
                        }
                        Part {
                            id: address
                            place: 1
                            wanted: root.peer !== ""
                            Dot {}
                            LogosText {
                                objectName: "peerAddress"
                                anchors.verticalCenter: parent.verticalCenter
                                text: Logic.short(root.peer)
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                                HoverHandler { id: overPeer }
                                LogosToolTip { text: Logic.clean(root.peer); visible: overPeer.hovered; placement: 7 }
                            }
                            LogosCopyButton {
                                anchors.verticalCenter: parent.verticalCenter
                                size: 20
                                iconSize: 13
                                value: root.peer
                            }
                        }
                        Part {
                            id: nameLink
                            place: 2
                            wanted: root.unnamed
                            Dot {}
                            LogosLink {
                                objectName: "nameLink"
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Name this person"
                                labelItem.font.pixelSize: Theme.typography.secondaryText
                                onActivated: root.nameRequested(root.titled)
                            }
                        }
                        Part {
                            id: protocol
                            place: 3
                            wanted: !!root.adapter
                            Dot {}
                            LogosText {
                                anchors.verticalCenter: parent.verticalCenter
                                text: root.adapter ? Logic.clean(root.adapter.info.protocol) : ""
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                        }
                        Part {
                            id: speaker
                            place: 4
                            wanted: composer.severalAccounts
                            Dot {}
                            LogosText {
                                anchors.verticalCenter: parent.verticalCenter
                                text: Logic.accountName(root.account)
                                color: Theme.palette.textSecondary
                                font.pixelSize: Theme.typography.secondaryText
                            }
                        }
                    }
                }
            }
            actions: [
                LogosIconButton {
                    objectName: "detailsButton"
                    flat: true
                    size: 36
                    iconSource: Icons.info
                    iconColor: root.store.panel === "details" ? Theme.palette.primary : Theme.palette.textSubtle
                    enabled: !!root.titled
                    Accessible.name: "Details"
                    onClicked: root.store.showPanel("details")
                    LogosToolTip { text: "Details"; visible: parent.hovered; placement: 7 }
                },
                LogosIconButton {
                    id: more
                    objectName: "moreButton"
                    flat: true
                    size: 36
                    iconSource: LogosIcons.more
                    iconColor: Theme.palette.textSubtle
                    enabled: !!root.listed
                    Accessible.name: "More"
                    onClicked: root.menuRequested(root.listed, more, null)
                }
            ]
        }

        StatusLine {
            margin: root.margin
            objectName: "stoppedNotice"
            Layout.fillWidth: true
            visible: !!root.adapter && !root.running
            severity: "warning"
            text: !root.adapter ? "" : Logic.clean(root.adapter.info.protocol)
                  + (root.adapter.state === "incompatible" ? " needs an update, or Hurdling Cats does." : " isn't running.")
            action: root.adapter && root.adapter.state === "not_running" ? (root.store.reconnect ? "Reconnecting…" : "Reconnect") : ""
            onActivated: root.store.startReconnect()
        }
        StatusLine {
            id: accountLine
            margin: root.margin
            // Connecting is only worth a word once it takes long.
            property bool late: false
            readonly property bool connecting: root.running && root.accountState === "connecting"
            objectName: "accountLine"
            Layout.fillWidth: true
            visible: root.running && (connecting ? late : root.accountState === "offline" || root.accountState === "attention")
            severity: connecting ? "info" : "warning"
            text: !root.account ? "" : connecting ? "Connecting…"
                  : root.accountState === "offline" ? "Offline: " + Logic.clean(root.account.state.value).replace(/\.$/, "") + ". You can read; sending may fail."
                  : Logic.clean(root.account.state.value || "")
            action: root.accountState === "attention" ? "Open settings" : ""
            onActivated: root.store.launch(root.adapter.info.settings_app)
            onConnectingChanged: late = false
            Timer { running: accountLine.connecting; interval: 5000; onTriggered: accountLine.late = true }
        }
        StatusLine {
            margin: root.margin
            objectName: "threadsLine"
            Layout.fillWidth: true
            visible: !!root.chat && root.chat.unread_threads > 0 && root.store.panel === ""
            text: root.chat ? Logic.plural(root.chat.unread_threads, "thread", "threads") + " with new replies" : ""
            action: "Show"
            onActivated: root.store.showPanel("threads")
        }
        StatusLine {
            margin: root.margin
            objectName: "lostReply"
            Layout.fillWidth: true
            visible: root.store.lostReplies.length > 0
            severity: "error"
            text: "A reply in a thread was not sent"
            action: "Open"
            onActivated: root.store.openLost(root.store.lostReplies[0])
        }

        LogosNotice {
            objectName: "windowError"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.small
            visible: root.running && root.store.main.error !== ""
            severity: LogosNotice.Error
            title: "Couldn't read the messages."
            message: Logic.clean(root.store.main.error)
            actions: [
                LogosButton {
                    text: "Try again"
                    compact: true
                    onClicked: root.store.main.refresh()
                }
            ]
        }

        MessageList {
            id: messages
            Layout.fillWidth: true
            Layout.fillHeight: true
            store: root.store
            timeline: root.store.main
            margin: root.margin
            emptyText: root.state_ === "invited" || root.state_ === "joinable" ? "" : "No messages yet"
            before: {
                var old = root.listed ? Logic.earlier(root.listed, root.store.conversations) : null
                if (!old)
                    return null
                var at = old.conversation.activity_ms
                return { text: "Earlier chat, until " + Logic.time(at, root.store.now)
                               + (Logic.sameDay(at, root.store.now) ? "" : " " + Logic.clock(at)) + " ·",
                         open: function () { root.store.open(old.place) } }
            }
            onReplyRequested: function (message) { composer.reply(message) }
            onEditRequested: function (message) { composer.edit(message) }
            onDeleteRequested: function (message, place) { root.deleteRequested(message, place) }
            onInfoRequested: function (message) { root.infoRequested(message, root.store.main.place) }
            onLeaving: root.focusComposer()
        }

        // In place of the composer, where nothing can be written.
        ColumnLayout {
            objectName: "instead"
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.medium
            visible: ["invited", "joinable", "read_only", "ended"].indexOf(root.state_) >= 0
            spacing: Theme.spacing.small
            LogosText {
                objectName: "insteadText"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
                color: Theme.palette.textSecondary
                text: root.waiting && root.store.waiting[root.store.selectedKey] === "open_chat"
                      ? "Starting a new chat. This can take a minute."
                      : root.state_ === "invited" ? "You're invited to this chat."
                      : root.state_ === "joinable" ? "You haven't joined this channel."
                      : root.state_ === "read_only" ? "You can only read this chat: " + root.why
                      : root.why || "This chat has ended."
            }
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                visible: root.state_ !== "read_only" && (root.state_ !== "ended" || root.peer !== "")
                spacing: Theme.spacing.small
                LogosButton {
                    objectName: "decline"
                    visible: root.state_ === "invited"
                    text: root.store.waiting[root.store.selectedKey] === "leave" ? "Declining…" : "Decline"
                    compact: true
                    enabled: !root.waiting && root.running
                    onClicked: root.store.leave(root.store.selected)
                }
                LogosButton {
                    objectName: "accept"
                    visible: root.state_ === "invited" || root.state_ === "joinable"
                    readonly property bool busy: root.store.waiting[root.store.selectedKey] === "accept_invite"
                    text: root.state_ === "invited" ? (busy ? "Accepting…" : "Accept") : busy ? "Joining…" : "Join"
                    compact: true
                    variant: LogosButton.Variant.Primary
                    enabled: !root.waiting && root.running
                    onClicked: root.store.accept(root.store.selected)
                }
                LogosButton {
                    objectName: "continueChat"
                    visible: root.state_ === "ended"
                    text: "Continue in a new chat"
                    compact: true
                    variant: LogosButton.Variant.Primary
                    enabled: !root.waiting && root.running
                    onClicked: root.store.continueChat(root.listed)
                }
            }
        }

        Composer {
            id: composer
            objectName: "composer"
            Layout.fillWidth: true
            Layout.leftMargin: root.margin
            Layout.rightMargin: root.margin
            Layout.topMargin: Theme.spacing.tiny
            Layout.bottomMargin: Theme.spacing.medium
            // A chat just opened may not be in the list yet, and one whose adapter stopped keeps its draft in sight.
            visible: root.state_ === "joined" || !root.chat
            enabled: root.running
            opacity: enabled ? 1 : 0.5
            store: root.store
            timeline: root.store.main
            purpose: "Message " + root.name
            onLeftUp: messages.focusNewest()
        }
    }
}
