import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Invites people to a group with a link that whoever has it can use. The link is kept nowhere but here, while this is open.
LogosDialog {
    id: root

    required property var store
    property var place: null
    property string link: ""
    property string note: ""
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    function begin(place_) {
        place = place_
        open()
        make()
    }

    function make() {
        if (busy)
            return
        forget()
        busy = true
        // Else a stray key on the button used last would make another link, and this one would be gone.
        answer.forceActiveFocus()
        var mine = asked
        store.inviteLink(place, function (r) {
            if (mine !== asked)
                return
            busy = false
            if (r.ok !== undefined) {
                var adapter = store.adapter(place.module), listed = store.index.byKey[Logic.key(place)]
                // Not the name that we gave it, which is ours alone.
                link = Logic.groupLink(r.ok.link, listed ? listed.conversation.name : "", adapter ? adapter.info.protocol : "")
                note = Logic.clean(r.ok.note)
            } else {
                error = r.error.code === "unavailable" ? "No answer. You can try again." : Logic.clean(r.error.message)
            }
        })
    }

    function forget() {
        asked++
        busy = false
        link = ""
        note = ""
        error = ""
    }

    title: "Invite people"
    focus: true
    preferredWidth: 440
    onClosed: forget()

    body: ColumnLayout {
        id: answer
        spacing: Theme.spacing.medium
        LogosText {
            objectName: "linkBusy"
            visible: root.busy
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "Making a link. This can take a minute."
        }
        LogosText {
            objectName: "linkNote"
            visible: text !== ""
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: root.note
        }
        LogosCopyableText {
            objectName: "inviteLink"
            visible: text !== ""
            Layout.fillWidth: true
            text: Logic.clean(root.link)
            copyText: root.link
            copyButtonItem.objectName: "copyLink"
            textItem.wrapMode: TextEdit.WrapAnywhere
        }
        LogosText {
            visible: root.link.indexOf("basecamp:") === 0
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.textSecondary
            text: "It opens in Hurdling Cats, which they need to have. They can also paste it in a new chat there."
        }
        LogosText {
            objectName: "linkError"
            visible: text !== ""
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Theme.palette.error
            text: root.error
        }
    }

    rightActions: [
        LogosButton {
            objectName: "linkClose"
            text: "Close"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "linkAgain"
            text: root.error ? "Try again" : "Make another link"
            compact: true
            enabled: !root.busy
            onClicked: root.make()
        }
    ]
}
