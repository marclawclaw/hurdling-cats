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
    property bool copied: false
    readonly property string address: account ? account.address : ""

    signal copyRequested(string text)

    function show(place_) {
        place = place_
        copied = false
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
        LogosCopyableText {
            objectName: "codeAddress"
            Layout.fillWidth: true
            text: Logic.clean(root.address)
            copyText: root.address
            textItem.wrapMode: TextEdit.WrapAnywhere
            textItem.font.family: Theme.typography.mono
        }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "Give it to people who should be able to write to you. A phone's camera reads it from the code, as plain text to put in a new chat."
        }
        LogosText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "For people with Hurdling Cats, a link is easier: it starts a chat with you, opened or pasted in a new chat. It has your address and your name in it."
        }
    }

    rightActions: [
        LogosButton {
            objectName: "codeLink"
            text: root.copied ? "Link copied" : "Copy link"
            compact: true
            onClicked: {
                root.copyRequested(Logic.contactLink(root.account, root.adapter.info.protocol))
                root.copied = true
            }
        },
        LogosButton { objectName: "codeClose"; text: "Close"; compact: true; onClicked: root.close() }
    ]
}
