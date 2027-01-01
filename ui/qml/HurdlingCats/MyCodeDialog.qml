import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// One of our own addresses, for somebody else to take over. Never an invitation, which would let anybody in who sees the screen.
LogosDialog {
    id: root

    required property var store
    // The module and account whose address it is.
    property var place: null
    readonly property var adapter: place ? store.adapter(place.module) : null
    readonly property var account: store.account(place)
    readonly property string address: account ? account.address : ""

    function show(place_) {
        place = place_
        if (address !== "")
            open()
    }

    // Signed out meanwhile.
    onAddressChanged: if (address === "") close()

    title: "Your address"
    focus: true
    preferredWidth: 440

    body: ColumnLayout {
        spacing: Theme.spacing.medium
        LogosText {
            objectName: "codeOf"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: root.account ? [Logic.named(root.account.name), Logic.clean(root.adapter.info.protocol)].filter(Boolean).join(" · ") : ""
        }
        // Black on white whatever the theme, with the margin that readers need.
        LogosQrCode {
            objectName: "myCode"
            Layout.alignment: Qt.AlignHCenter
            visible: valid
            size: 240
            text: root.address
            Accessible.name: "QR code of your address"
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spacing.small
            AddressBlocks {
                objectName: "codeAddress"
                Layout.fillWidth: true
                address: root.address
                grouped: !!root.adapter && !!root.adapter.info.address_is_key
            }
            LogosCopyButton { objectName: "copyCode"; value: root.address }
        }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "Give it to people who should be able to write to you. A phone's camera reads it from the code, as plain text to put in a new chat."
        }
    }

    rightActions: [
        LogosButton { objectName: "codeClose"; text: "Close"; compact: true; onClicked: root.close() }
    ]
}
