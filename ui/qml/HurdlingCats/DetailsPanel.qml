import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

// Everything about the open chat, on one page that scrolls: the list of members with the rest above and below.
ListView {
    id: root

    required property var store
    readonly property var listed: store.titled
    readonly property var chat: listed ? listed.conversation : ({ state: {} })
    readonly property string peer: chat.kind === "direct" && chat.peer || ""
    readonly property string module: listed ? listed.place.module : ""
    readonly property var account: listed ? store.account(listed.place) : null
    readonly property bool inside: chat.state.type !== "invited" && chat.state.type !== "joinable"
    readonly property bool hasThreads: store.main.messages.some(function (m) { return !!m.thread || m.can.indexOf("thread") >= 0 })
    property string filter: ""

    signal nameRequested(var listed)
    signal verifyRequested(var person)
    signal memberMenuRequested(var member, var item, var at)
    signal leaveRequested(var listed)
    signal inviteRequested(var listed)

    objectName: "detailsPanel"
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    LogosScrollBar.vertical: LogosScrollBar {}

    model: store.members.filter(function (m) {
        var q = filter.trim().toLowerCase()
        var who = Logic.person(m, root.module, root.store.names)
        return q === "" || [who.name, m.name, m.address].some(function (s) { return Logic.clean(s).toLowerCase().indexOf(q) >= 0 })
    })

    component Fact: ColumnLayout {
        property alias label: label.text
        property alias text: value.text
        visible: text !== ""
        Layout.fillWidth: true
        spacing: 2
        LogosText { id: label; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
        LogosText { id: value; Layout.fillWidth: true; wrapMode: Text.Wrap }
    }

    header: ColumnLayout {
        width: root.width
        spacing: Theme.spacing.medium

        ColumnLayout {
            Layout.fillWidth: true
            Layout.margins: Theme.spacing.large
            Layout.bottomMargin: 0
            spacing: Theme.spacing.tiny
            LogosText {
                objectName: "detailsName"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.pixelSize: 18
                font.weight: Theme.typography.weightBold
                text: root.listed ? Logic.title(root.listed) : ""
            }
            LogosText {
                readonly property string own: Logic.clean(root.chat.name)
                visible: !!root.listed && !!root.listed.mark.name && own !== "" && own !== Logic.clean(root.listed.mark.name)
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Theme.palette.textSecondary
                text: root.peer ? "Calls themselves " + own : "Its own name is " + own
            }
            LogosLink {
                objectName: "detailsRename"
                text: !root.peer ? "Rename for me" : root.listed.mark.name ? "Change the name" : "Name this person"
                onActivated: root.nameRequested(root.listed)
            }
            RenameGroup {
                Layout.fillWidth: true
                store: root.store
                listed: root.listed
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.large
            Layout.rightMargin: Theme.spacing.large
            spacing: Theme.spacing.medium
            ColumnLayout {
                visible: root.peer !== ""
                Layout.fillWidth: true
                spacing: 2
                LogosText { text: "Address"; color: Theme.palette.textTertiary; font.pixelSize: Theme.typography.secondaryText }
                LogosCopyableText {
                    objectName: "detailsAddress"
                    Layout.fillWidth: true
                    text: Logic.clean(root.peer)
                    copyText: root.peer
                    textItem.wrapMode: TextEdit.WrapAnywhere
                }
                RowLayout {
                    readonly property bool verified: root.store.isVerified(root.module, root.peer)
                    visible: verified || root.store.canVerify(root.module)
                    spacing: Theme.spacing.small
                    VerifiedMark { objectName: "detailsVerified"; visible: parent.verified; said: true }
                    LogosLink {
                        objectName: "detailsVerify"
                        text: parent.verified ? "Remove" : "Verify this person…"
                        Accessible.name: parent.verified ? "Remove the Verified mark" : text
                        onActivated: {
                            if (parent.verified)
                                root.store.verifyPerson(root.module, root.peer, false)
                            else
                                root.verifyRequested({ address: root.peer, name: root.chat.name })
                        }
                    }
                }
            }
            Fact { label: "Protocol"; text: root.listed ? Logic.clean(root.listed.protocol) : "" }
            Fact {
                label: "Your account"
                text: root.account ? [Logic.clean(root.account.name), Logic.short(root.account.address), root.account.temporary ? "throwaway" : ""]
                                     .filter(Boolean).join(" · ") : ""
            }
            Fact { label: "Who can read this"; text: Logic.clean(root.chat.security) }
            Fact {
                objectName: "invitersFact"
                label: "Who can invite"
                text: invitersRow.visible || !root.chat.inviters || root.chat.state.type === "ended" ? "" : invitersRow.choices[root.chat.inviters === "admins" ? 1 : 0]
            }
            Fact {
                label: "In spaces"
                text: root.listed ? (root.store.index.spacesOf[Logic.key(root.listed.place)] || []).map(Logic.spaceTitle).join(", ") : ""
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0
            LogosListRow {
                objectName: "pinnedRow"
                visible: root.inside
                Layout.fillWidth: true
                title: "Pinned"
                accessory: LogosSwitch {
                    checked: !!root.listed && root.listed.mark.pinned
                    onToggled: root.store.setMark(root.listed, { pinned: checked })
                }
            }
            LogosListRow {
                visible: root.inside
                Layout.fillWidth: true
                title: "Muted"
                accessory: LogosSwitch {
                    checked: !!root.listed && root.listed.mark.muted
                    onToggled: root.store.setMark(root.listed, { muted: checked })
                }
            }
            LogosListRow {
                objectName: "threadsRow"
                visible: root.hasThreads
                Layout.fillWidth: true
                title: "Threads"
                showChevron: true
                onClicked: root.store.showPanel("threads")
            }
            LogosListRow {
                id: invitersRow
                objectName: "invitersRow"
                readonly property var choices: ["Everyone", "Only admins"]
                // What was just chosen, until it is so.
                readonly property var chosen: root.listed ? root.store.changing(root.listed.place, "set_inviters")[0] : undefined
                readonly property string who: chosen ? chosen.who : root.chat.inviters || ""
                visible: Logic.can(root.chat, "set_inviters")
                Layout.fillWidth: true
                title: "Who can invite"
                subtitle: chosen ? "Changing…" : ""
                accessory: LogosComboBox {
                    objectName: "inviters"
                    implicitWidth: 140
                    enabled: !invitersRow.chosen
                    model: invitersRow.choices
                    currentIndex: ["everyone", "admins"].indexOf(invitersRow.who)
                    Accessible.name: invitersRow.title
                    onActivated: function (index) {
                        var who = index ? "admins" : "everyone"
                        if (who !== invitersRow.who)
                            root.store.manage(root.listed.place, { type: "set_inviters", who: who }, "Couldn't change who can invite")
                    }
                }
            }
            LogosListRow {
                id: disappearingRow
                objectName: "disappearingRow"
                readonly property var offer: root.chat.disappearing || null
                readonly property var chosen: root.listed ? root.store.changing(root.listed.place, "set_disappearing")[0] : undefined
                readonly property int seconds: chosen ? chosen.after_s : offer ? offer.after_s : 0
                readonly property var choices: Logic.spans(seconds)
                visible: !!offer && offer.can_set
                Layout.fillWidth: true
                title: "Disappearing messages"
                subtitle: chosen ? "Changing…" : seconds ? "New messages go for everyone, this long after they're read" : ""
                accessory: LogosComboBox {
                    objectName: "disappearing"
                    // Narrower than its like above, for the longer title.
                    implicitWidth: 120
                    enabled: !disappearingRow.chosen
                    model: disappearingRow.choices.map(function (s) { return s ? Logic.span(s) : "Off" })
                    currentIndex: disappearingRow.choices.indexOf(disappearingRow.seconds)
                    Accessible.name: disappearingRow.title
                    onActivated: function (index) {
                        var seconds = disappearingRow.choices[index]
                        if (seconds !== disappearingRow.seconds)
                            root.store.manage(root.listed.place, { type: "set_disappearing", after_s: seconds }, "Couldn't change how long messages stay")
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.large
            Layout.rightMargin: Theme.spacing.large
            LogosText {
                objectName: "membersTitle"
                visible: root.store.members.length > 0
                Layout.fillWidth: true
                // Who is in it now, nobody tells us once it is over.
                text: (Logic.isEnded(root.listed) ? "Who was here (" : "Members (") + root.store.members.length + ")"
                font.weight: Theme.typography.weightBold
            }
            LogosButton {
                objectName: "detailsInvite"
                visible: !!root.store.current && !!root.chat.invites && root.chat.invites !== "none"
                text: "Invite people…"
                compact: true
                onClicked: root.inviteRequested(root.listed)
            }
        }
        LogosTextField {
            objectName: "memberFilter"
            visible: root.store.members.length >= 20
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spacing.large
            Layout.rightMargin: Theme.spacing.large
            placeholderText: "Find a member"
            onTextChanged: root.filter = text
        }
    }

    delegate: Item {
        id: member
        required property var modelData
        readonly property var who: Logic.person(modelData, root.module, root.store.names)
        objectName: "member"
        width: ListView.view.width
        height: Math.max(lines.implicitHeight, avatar.size) + Theme.spacing.medium

        Rectangle { anchors.fill: parent; color: Theme.palette.overlayLight; visible: over.hovered && !member.modelData.me }
        HoverHandler { id: over }
        TapHandler {
            enabled: !member.modelData.me
            acceptedButtons: Qt.RightButton
            onTapped: function (point) { root.memberMenuRequested(member.modelData, member, point.position) }
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.spacing.large
            anchors.rightMargin: Theme.spacing.small
            spacing: Theme.spacing.small
            Avatar {
                id: avatar
                objectName: "memberAvatar"
                face: Logic.personFace(member.modelData, root.module, root.store.names)
                size: 28
            }
            Column {
                id: lines
                Layout.fillWidth: true
                Row {
                    width: parent.width
                    spacing: 6
                    LogosText {
                        objectName: "memberName"
                        width: Math.min(implicitWidth, parent.width - (mark.visible ? mark.width + parent.spacing : 0))
                        // Somebody who is still joining has that after the name.
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        text: member.who.name
                    }
                    VerifiedMark {
                        id: mark
                        objectName: "memberVerified"
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !member.modelData.me && root.store.isVerified(root.module, member.modelData.address)
                    }
                }
                LogosText {
                    width: parent.width
                    visible: text !== ""
                    elide: Text.ElideMiddle
                    color: Theme.palette.textTertiary
                    font.pixelSize: 11
                    text: member.modelData.me ? Logic.short(member.modelData.address) : member.who.address
                }
            }
            LogosText {
                objectName: "memberChanging"
                readonly property var place: root.listed ? root.listed.place : null
                readonly property var mine: function (c) { return c.address === member.modelData.address }
                visible: text !== ""
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                text: root.store.changing(place, "remove").some(mine) ? "Removing…"
                      : root.store.changing(place, "set_role").some(mine) ? "Changing…" : ""
            }
            LogosBadge {
                objectName: "memberRole"
                visible: member.modelData.role === "admin"
                text: "Admin"
                color: Theme.palette.textSecondary
                // Under each other, though we have no menu.
                Layout.rightMargin: memberMore.visible ? 0 : memberMore.size + Theme.spacing.small
            }
            LogosIconButton {
                id: memberMore
                objectName: "memberMore"
                visible: !member.modelData.me
                flat: true
                size: 28
                iconSize: 16
                iconSource: LogosIcons.more
                Accessible.name: "More about " + member.who.name
                onClicked: root.memberMenuRequested(member.modelData, memberMore, null)
            }
        }
    }

    footer: Item {
        width: root.width
        height: leave.visible ? leave.implicitHeight + Theme.spacing.large * 2 : 0
        LogosButton {
            id: leave
            objectName: "detailsLeave"
            readonly property bool busy: root.store.waiting[root.store.selectedKey] === "leave"
            visible: root.inside && !!root.store.current && Logic.canLeave(root.listed)
            anchors.centerIn: parent
            text: !root.listed ? "" : !busy ? Logic.leaveLabel(root.listed) : root.chat.state.type === "ended" ? "Deleting…" : "Leaving…"
            compact: true
            enabled: !busy
            onClicked: root.leaveRequested(root.listed)
        }
    }
}
