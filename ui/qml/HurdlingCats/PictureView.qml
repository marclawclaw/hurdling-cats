import QtQuick
import QtQuick.Controls

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

// A message's picture over the whole app. A click anywhere or Esc closes it.
Popup {
    id: root

    required property var store
    // What `store.viewing` holds: {place, message}. Kept while it fades.
    readonly property var of: store.viewing
    readonly property var body: of ? of.message.body.value : null

    objectName: "pictureView"
    width: parent ? parent.width : 0
    height: parent ? parent.height : 0
    modal: true
    focus: true
    padding: 0
    visible: !!of
    onClosed: store.viewing = null

    Overlay.modal: Item {}
    background: Rectangle { color: Theme.colors.getColor(Theme.palette.background, 0.94) }

    contentItem: Item {
        Keys.onPressed: function (event) {
            if ([Qt.Key_Return, Qt.Key_Enter, Qt.Key_Space].indexOf(event.key) >= 0) {
                event.accepted = true
                root.close()
            }
        }
        TapHandler { onTapped: root.close() }

        LogosText {
            id: title
            objectName: "viewedName"
            anchors { left: parent.left; right: closeButton.left; verticalCenter: closeButton.verticalCenter; leftMargin: Theme.spacing.large }
            elide: Text.ElideMiddle
            text: root.body ? Logic.clean(root.body.name) : ""
            color: Theme.palette.textSecondary
        }
        LogosIconButton {
            id: closeButton
            objectName: "closePicture"
            anchors { right: parent.right; top: parent.top; margins: Theme.spacing.small }
            flat: true
            size: 36
            iconSource: LogosIcons.close
            Accessible.name: "Close"
            onClicked: root.close()
        }
        Item {
            id: middle
            anchors { left: parent.left; right: parent.right; top: closeButton.bottom; bottom: caption.top; margins: Theme.spacing.large; topMargin: Theme.spacing.small }
            Picture {
                objectName: "viewedPicture"
                anchors.centerIn: parent
                width: implicitWidth
                height: implicitHeight
                pictures: root.store.pictures
                what: root.of ? Logic.pictureOf(root.of.place, root.of.message) : null
                size: root.body ? Qt.size(root.body.image.width, root.body.image.height) : Qt.size(0, 0)
                room: Qt.size(Math.max(1, middle.width), Math.max(1, middle.height))
                name: title.text
            }
        }
        LogosText {
            id: caption
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: Theme.spacing.large }
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
            text: root.body && root.body.caption ? Logic.clean(root.body.caption) : ""
        }
    }
}
