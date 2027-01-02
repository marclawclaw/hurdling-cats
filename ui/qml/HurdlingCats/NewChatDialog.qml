import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

LogosDialog {
    id: root

    required property var store
    readonly property var from: picker.from
    readonly property bool canMakeGroups: store.adapters.some(function (a) {
        return a.accounts.some(function (x) { return x.new_groups !== "none" })
    })
    // Somebody's link that this starts a chat from, as Logic.asked has it. Null where the person types an address.
    property var link: null
    // Which addresses lead to groups: see `group_address` in the contract.
    readonly property var groupAddress: from && from.groupAddress !== undefined ? from.groupAddress : null
    readonly property bool joins: link ? link.intent === "chat.group.join" : Logic.leadsToGroup(groupAddress, address.text)
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    // With the key of the account that was chosen here.
    signal groupRequested(string from)
    signal codeRequested(var place)
    signal linkPasted(var link)

    // Starts with an address typed elsewhere, or none.
    function begin(to) {
        var pasted = Logic.readLink(to || "")
        if (pasted)
            return linkPasted(pasted)
        link = null
        prepare(to)
    }

    // Starts with somebody's link, as Logic.asked has it. There is an account for it.
    function follow(link_) {
        link = link_
        prepare(link.to)
        // Not on the button that says yes.
        no.forceActiveFocus()
    }

    function prepare(to) {
        address.text = to || ""
        name.text = ""
        error = ""
        picker.begin("")
        open()
        address.textInput.forceActiveFocus()
    }

    function start() {
        // A long invitation may have been copied with line breaks in it.
        var to = address.text.replace(/\s*[\r\n\u2028\u2029]+\s*/g, "").trim()
        if (!from || to === "" || busy)
            return
        busy = true
        error = ""
        var mine = ++asked
        store.setUi({ from: from.key })
        store.openChat(from.module, from.account, to, joins ? "" : name.text.trim(), function (r) {
            if (mine !== asked)
                return
            busy = false
            if (r.ok !== undefined) {
                close()
                store.open(r.ok)
            } else {
                error = r.error.code === "unavailable"
                        ? "No answer. The chat may have been started: look in the list before trying again."
                        : Logic.clean(r.error.message)
            }
        })
    }

    title: !link ? "New chat" : joins ? "Join this group?" : "Start this chat?"
    focus: true
    preferredWidth: 440
    onClosed: {
        asked++
        busy = false
        // It may be an invitation, which is a secret.
        address.text = ""
        link = null
    }

    component Label: LogosText {
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }

    body: ColumnLayout {
        spacing: Theme.spacing.small
        LogosText {
            objectName: "linkSays"
            visible: !!root.link
            Layout.fillWidth: true
            Layout.bottomMargin: Theme.spacing.small
            wrapMode: Text.Wrap
            text: {
                if (!root.link)
                    return ""
                var who = root.joins ? "join " + (root.link.name ? "a group called " + root.link.name : "a group")
                                     : "chat with " + (root.link.name ? "somebody who calls themselves " + root.link.name : "somebody")
                return "You opened a link to " + who + " on " + Logic.clean(root.link.protocol)
                       + ". Anybody can make such a link, with any name in it. Go on if you trust where you got it."
                       + (root.joins ? " Whoever made it, and the group's members, will see your address." : "")
            }
        }
        AccountPicker {
            id: picker
            name: "accountPicker"
            protocol: root.link ? root.link.protocol : ""
            store: root.store
            enabled: !root.busy
        }
        // The dialog stays open meanwhile, with what was typed.
        StatusLine {
            objectName: "newChatTrouble"
            visible: !!root.from && root.from.state.type === "attention"
            Layout.fillWidth: true
            margin: Theme.spacing.small
            severity: "warning"
            text: visible ? Logic.clean(root.from.state.value || "") : ""
            action: "Open settings"
            onActivated: root.store.launch(root.from.settings)
        }
        Label {
            objectName: "addressLabel"
            visible: !root.link || !root.joins
            text: root.link ? "Their address" : root.groupAddress === null ? "Address" : root.groupAddress === "" ? "Invitation" : "Address or invitation"
        }
        LogosCopyableText {
            objectName: "linkAddress"
            visible: !!root.link && !root.joins
            Layout.fillWidth: true
            text: root.link ? root.link.to : ""
            copyText: text
            textItem.wrapMode: TextEdit.WrapAnywhere
            textItem.font.family: Theme.typography.mono
        }
        LogosTextField {
            id: address
            objectName: "addressField"
            visible: !root.link
            Layout.fillWidth: true
            onTextChanged: {
                var pasted = root.opened && !root.link ? Logic.readLink(text) : null
                if (pasted) {
                    root.close()
                    root.linkPasted(pasted)
                }
            }
            placeholderText: root.from ? root.from.hint : ""
            enabled: !root.busy
            Keys.onReturnPressed: root.start()
            Keys.onEnterPressed: root.start()
        }
        Label { visible: name.visible; text: "Name for this person (only you see it)" }
        LogosTextField {
            id: name
            objectName: "nameField"
            visible: !root.joins
            Layout.fillWidth: true
            placeholderText: "Optional"
            enabled: !root.busy
            Keys.onReturnPressed: root.start()
            Keys.onEnterPressed: root.start()
        }
        LogosText {
            objectName: "openError"
            Layout.fillWidth: true
            visible: text !== ""
            wrapMode: Text.Wrap
            color: Theme.palette.error
            text: root.error
        }
        LogosText {
            visible: root.busy
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: (root.joins ? "Asking to join." : "Starting the chat.") + " This can take a minute."
        }
        Rectangle {
            visible: own.visible || more.visible
            Layout.fillWidth: true
            Layout.topMargin: Theme.spacing.small
            Layout.preferredHeight: 1
            color: Theme.palette.border
        }
        RowLayout {
            visible: own.visible
            Layout.fillWidth: true
            Label { Layout.fillWidth: true; text: "Your address, to give to others" }
            LogosLink {
                objectName: "newChatCode"
                text: "QR code or link"
                labelItem.font.pixelSize: Theme.typography.secondaryText
                onActivated: root.codeRequested({ module: root.from.module, account: root.from.account })
            }
        }
        LogosCopyableText {
            id: own
            objectName: "ownAddress"
            visible: text !== "" && !root.link
            Layout.fillWidth: true
            text: root.from ? Logic.clean(root.from.address) : ""
            copyText: root.from ? root.from.address : ""
            textItem.wrapMode: TextEdit.WrapAnywhere
        }
        LogosLink {
            id: more
            objectName: "makeGroup"
            visible: root.canMakeGroups && !root.link
            text: "Make a group instead"
            labelItem.font.pixelSize: Theme.typography.secondaryText
            onActivated: {
                root.close()
                root.groupRequested(picker.chosen)
            }
        }
    }

    rightActions: [
        LogosButton {
            id: no
            objectName: "newChatCancel"
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "startButton"
            text: root.joins ? "Join" : "Start chat"
            compact: true
            variant: LogosButton.Variant.Primary
            enabled: !root.busy && !!root.from && address.text.trim() !== ""
            onClicked: root.start()
        }
    ]
}
