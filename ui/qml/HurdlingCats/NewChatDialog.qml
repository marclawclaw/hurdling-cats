import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

LogosDialog {
    id: root

    required property var store
    readonly property var accounts: store.adapters.reduce(function (all, a) {
        return all.concat(a.accounts.map(function (x) {
            return { key: JSON.stringify([a.module, x.id]), label: Logic.accountName(x) + " · " + Logic.clean(a.info.protocol),
                     module: a.module, account: x.id, address: x.address, hint: Logic.clean(a.info.address_hint),
                     protocol: Logic.clean(a.info.protocol), app: a.info.settings_app }
        }))
    }, [])
    // The key of the account to write from. The picker's index means another one when accounts come and go.
    property string chosen: ""
    readonly property var from: accounts.find(function (a) { return a.key === chosen }) || null
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    // Starts with an address typed elsewhere, or none.
    function begin(to) {
        address.text = to || ""
        name.text = ""
        error = ""
        var last = accounts.findIndex(function (a) { return a.key === store.ui.from })
        chosen = accounts.length ? accounts[Math.max(0, last)].key : ""
        picker.follow()
        open()
        address.textInput.forceActiveFocus()
    }

    function start() {
        var to = address.text.trim()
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
    }

    component Label: LogosText {
        color: Theme.palette.textSecondary
        font.pixelSize: Theme.typography.secondaryText
    }

    body: ColumnLayout {
        spacing: Theme.spacing.small
        Label { visible: picker.visible; text: "From" }
        LogosComboBox {
            id: picker
            objectName: "accountPicker"
            Layout.fillWidth: true
            visible: root.accounts.length > 1 || root.accounts.length > 0 && !root.from
            model: root.accounts
            function follow() {
                currentIndex = root.accounts.findIndex(function (a) { return a.key === root.chosen })
            }
            onModelChanged: follow()
            onActivated: function (index) { root.chosen = root.accounts[index].key }
            textRole: "label"
            enabled: !root.busy
        }
        Label { text: "Address" }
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
            Layout.fillWidth: true
            Layout.topMargin: Theme.spacing.small
            Layout.preferredHeight: 1
            color: Theme.palette.border
        }
        Label { text: "Your address, to give to others" }
        LogosCopyableText {
            objectName: "ownAddress"
            Layout.fillWidth: true
            text: root.from ? Logic.clean(root.from.address) : ""
            copyText: root.from ? root.from.address : ""
            textItem.wrapMode: TextEdit.WrapAnywhere
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.spacing.tiny
            Label { text: "To make a group, open" }
            LogosLink {
                text: root.from ? root.from.protocol + " settings" : ""
                labelItem.font.pixelSize: Theme.typography.secondaryText
                onActivated: {
                    root.close()
                    root.store.launch(root.from.app)
                }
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
