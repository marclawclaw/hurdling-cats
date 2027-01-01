import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Asks the person to compare an address with its owner. Only where an address is a key: see Store.canVerify.
LogosDialog {
    id: root

    required property var store
    // The chat they are in, and who they are: {address, name}, as they were when this was opened.
    property var place: null
    property var person: ({ address: "", name: null })
    readonly property string who: place ? Logic.person(person, place.module, store.names).name : ""
    readonly property string own: {
        var account = store.account(place)
        return account ? account.address : ""
    }

    signal codeRequested(var place)

    function ask(place_, person_) {
        place = place_
        person = { address: person_.address, name: person_.name }
        open()
        // Not on the button that says yes.
        no.forceActiveFocus()
    }

    title: "Verify this person"
    focus: true
    preferredWidth: 440

    body: ColumnLayout {
        spacing: Theme.spacing.medium
        LogosText {
            objectName: "verifyText"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "Is this the address on their own screen? Compare all of it, in person or on a call. Not in this chat, where somebody else could be answering."
        }
        LogosText {
            objectName: "verifyWho"
            // Without a name this is the address, which is below.
            visible: text !== Logic.short(root.person.address)
            Layout.fillWidth: true
            elide: Text.ElideRight
            font.weight: Theme.typography.weightBold
            text: root.who
        }
        LogosCopyableText {
            objectName: "verifyAddress"
            Layout.fillWidth: true
            text: Logic.clean(root.person.address)
            copyText: root.person.address
            textItem.wrapMode: TextEdit.WrapAnywhere
            textItem.font.family: Theme.typography.mono
            textItem.font.pixelSize: 18
        }
        Rectangle {
            visible: root.own !== ""
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: Theme.palette.border
        }
        RowLayout {
            visible: root.own !== ""
            Layout.fillWidth: true
            LogosText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Theme.palette.textSecondary
                font.pixelSize: Theme.typography.secondaryText
                text: "Your address, for them to check you"
            }
            LogosLink {
                objectName: "verifyOwnCode"
                text: "Show as QR code"
                labelItem.font.pixelSize: Theme.typography.secondaryText
                onActivated: root.codeRequested(root.place)
            }
        }
        LogosCopyableText {
            objectName: "verifyOwn"
            visible: root.own !== ""
            Layout.fillWidth: true
            text: Logic.clean(root.own)
            copyText: root.own
            textItem.wrapMode: TextEdit.WrapAnywhere
            textItem.font.family: Theme.typography.mono
        }
    }

    rightActions: [
        LogosButton {
            id: no
            objectName: "verifyCancel"
            text: "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "verifyYes"
            text: "It matches"
            compact: true
            variant: LogosButton.Variant.Primary
            onClicked: {
                root.store.verifyPerson(root.place.module, root.person.address, true)
                root.close()
            }
        }
    ]
}
