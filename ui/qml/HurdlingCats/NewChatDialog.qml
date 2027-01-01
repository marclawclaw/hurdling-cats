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
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    // With the key of the account that was chosen here.
    signal groupRequested(string from)
    signal codeRequested(var place)

    // Starts with an address typed elsewhere, or none.
    function begin(to) {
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
        store.openChat(from.module, from.account, to, name.text.trim(), function (r) {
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

    title: "New chat"
    focus: true
    preferredWidth: 440
    onClosed: {
        asked++
        busy = false
        // It may be an invitation, which is a secret.
        address.text = ""
    }

    component Label: LogosText {
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }

    body: ColumnLayout {
        spacing: Theme.spacing.small
        AccountPicker {
            id: picker
            name: "accountPicker"
            store: root.store
            enabled: !root.busy
        }
        Label { text: root.from && root.from.address === "" ? "Invitation or address" : "Address" }
        LogosTextField {
            id: address
            objectName: "addressField"
            Layout.fillWidth: true
            placeholderText: root.from ? root.from.hint : ""
            enabled: !root.busy
            Keys.onReturnPressed: root.start()
            Keys.onEnterPressed: root.start()
        }
        Label { text: "Name, only for you" }
        LogosTextField {
            id: name
            objectName: "nameField"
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
            text: "Starting the chat. This can take a minute."
        }
        Rectangle {
            visible: own.visible || root.canMakeGroups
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
                text: "Show as QR code"
                labelItem.font.pixelSize: Theme.typography.secondaryText
                onActivated: root.codeRequested({ module: root.from.module, account: root.from.account })
            }
        }
        LogosCopyableText {
            id: own
            objectName: "ownAddress"
            visible: text !== ""
            Layout.fillWidth: true
            text: root.from ? Logic.clean(root.from.address) : ""
            copyText: root.from ? root.from.address : ""
            textItem.wrapMode: TextEdit.WrapAnywhere
        }
        LogosLink {
            objectName: "makeGroup"
            visible: root.canMakeGroups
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
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "startButton"
            text: "Start chat"
            compact: true
            variant: LogosButton.Variant.Primary
            enabled: !root.busy && !!root.from && address.text.trim() !== ""
            onClicked: root.start()
        }
    ]
}
