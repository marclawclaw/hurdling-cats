import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// Makes a group and invites people to it, or only invites, once there is a group.
LogosDialog {
    id: root

    required property var store
    // The group, or null until it is made. From then on nothing here makes another.
    property var place: null
    // It was made here, so it is there even if inviting fails.
    property bool made: false
    readonly property var adapter: place ? store.adapter(place.module) : null
    readonly property string hint: place ? adapter ? Logic.clean(adapter.info.address_hint) : "" : picker.from ? picker.from.hint : ""
    // People can only be invited with a link, once the group is made.
    readonly property bool byLink: !place && !!picker.from && picker.from.newGroups === "link"
    readonly property var addresses: people.text.split(/[\s,]+/).filter(function (a, i, all) { return a !== "" && all.indexOf(a) === i })
    readonly property bool complete: place ? addresses.length > 0 : !!picker.from && name.text.trim() !== ""
    property bool busy: false
    property string error: ""
    // Marks the request whose answer still matters.
    property int asked: 0

    // Invites to this group, or makes one: from the account with this key, or the one used last.
    signal linkRequested(var place)

    function begin(place_, from) {
        place = place_
        made = false
        name.text = ""
        people.text = ""
        error = ""
        picker.begin(from)
        open()
        ;(place ? people : name).textInput.forceActiveFocus()
    }

    function submit() {
        if (busy || !complete)
            return
        busy = true
        error = ""
        if (place)
            return invite()
        var mine = ++asked
        store.setUi({ from: picker.from.key })
        store.createGroup(picker.from.module, picker.from.account, name.text.trim(), function (r) {
            if (mine !== asked)
                return
            if (r.ok === undefined)
                return failed(r.error.code === "unavailable"
                              ? "No answer. The group may have been made: look in the list before trying again."
                              : Logic.clean(r.error.message))
            var alone = byLink || addresses.length === 0
            place = r.ok
            made = true
            if (!alone)
                invite()
            else
                finish()
        })
    }

    function invite() {
        var mine = ++asked
        store.invite(place, addresses, function (r) {
            if (mine !== asked)
                return
            if (r.ok !== undefined)
                return finish()
            failed((made ? "The group is made, but inviting didn't work. " : "")
                   + (r.error.code === "unavailable" ? "No answer. They may have been invited: look at the members before trying again."
                                                     : Logic.clean(r.error.message)))
        })
    }

    function failed(why) {
        busy = false
        error = why
        // Else the field or button used last has the keyboard, and a stray key would try again.
        problem.forceActiveFocus()
    }

    function finish() {
        var to = place
        close()
        store.open(to)
    }

    title: place ? "Invite people" : "New group"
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
        AccountPicker {
            id: picker
            name: "groupAccount"
            store: root.store
            forGroups: true
            visible: choice && !root.place
            enabled: !root.busy
        }
        Label { visible: name.visible; text: "Group name" }
        LogosTextField {
            id: name
            objectName: "groupName"
            Layout.fillWidth: true
            visible: !root.place
            enabled: !root.busy
            Keys.onReturnPressed: root.submit()
            Keys.onEnterPressed: root.submit()
        }
        Label { visible: people.visible; text: root.place ? "People" : "People, optional" }
        LogosTextField {
            id: people
            objectName: "groupPeople"
            Layout.fillWidth: true
            visible: !root.byLink
            placeholderText: root.hint
            enabled: !root.busy
            Keys.onReturnPressed: root.submit()
            Keys.onEnterPressed: root.submit()
        }
        Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: root.byLink ? "Once it is made, its details give you a link to invite people with."
                              : "Their addresses, with spaces or commas between them."
        }
        LogosLink {
            objectName: "groupByLink"
            readonly property var listed: root.place ? root.store.index.byKey[Logic.key(root.place)] : null
            visible: !!listed && listed.conversation.invites === "either"
            text: "Invite with a link instead"
            labelItem.font.pixelSize: Theme.typography.secondaryText
            onActivated: {
                var to = root.place
                root.close()
                root.linkRequested(to)
            }
        }
        LogosText {
            id: problem
            objectName: "groupError"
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
            text: (root.place ? "Inviting." : "Making the group.") + " This can take a minute."
        }
    }

    rightActions: [
        LogosButton {
            objectName: "groupCancel"
            text: root.made ? "Close" : "Cancel"
            compact: true
            onClicked: root.close()
        },
        LogosButton {
            objectName: "groupButton"
            text: root.place ? "Invite" : "Create group"
            compact: true
            variant: LogosButton.Variant.Primary
            enabled: !root.busy && root.complete
            onClicked: root.submit()
        }
    ]
}
