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
            return { label: Logic.clean(a.info.protocol + " · " + x.address), module: a.module, account: x.id,
                     hint: Logic.clean(a.info.address_hint) }
        }))
    }, [])
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    function start() {
        var from = accounts[picker.currentIndex]
        var to = address.text.trim()
        if (!from || to === "" || busy)
            return
        busy = true
        error = ""
        var mine = ++asked
        store.openChat(from.module, from.account, to, function (r) {
            if (mine !== asked)
                return
            busy = false
            if (r.ok !== undefined) {
                address.text = ""
                close()
                store.open(r.ok)
            } else {
                error = r.error.code === "unavailable"
                        ? "No answer. The chat may have been started: look in the list before trying again."
                        : Logic.clean(r.error.message)
            }
        })
    }

    title: "Start a chat"
    preferredWidth: 440
    onAboutToShow: {
        error = ""
        address.forceActiveFocus()
    }
    onClosed: {
        asked++
        busy = false
    }

    body: ColumnLayout {
        spacing: Theme.spacing.small
        LogosText { text: "From account" }
        LogosComboBox {
            id: picker
            objectName: "accountPicker"
            Layout.fillWidth: true
            model: root.accounts
            textRole: "label"
            enabled: !root.busy
        }
        LogosText { text: "Address" }
        LogosTextField {
            id: address
            objectName: "addressField"
            Layout.fillWidth: true
            placeholderText: root.accounts[picker.currentIndex] ? root.accounts[picker.currentIndex].hint : ""
            enabled: !root.busy
            Keys.onReturnPressed: root.start()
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
            text: "Starting the chat. This can take up to a minute."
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
            text: "Start"
            compact: true
            variant: LogosButton.Variant.Primary
            enabled: !root.busy && address.text.trim() !== ""
            onClicked: root.start()
        }
    ]
}
