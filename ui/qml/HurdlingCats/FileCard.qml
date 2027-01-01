import QtQuick
import QtQuick.Layouts

import Logos.Theme
import Logos.Controls
import Logos.Icons

import "logic.js" as Logic

// A file: its name and size. Or a voice message, to be played.
Rectangle {
    id: root

    required property var sounds
    // Tells it from others that play.
    required property string soundId
    // What to play: see Sounds.toggle.
    property var what: null
    property string name: ""
    property int bytes: 0
    // Null for a file that is no voice message.
    property var duration: null
    property bool savable: false

    readonly property bool voice: duration !== null && duration !== undefined
    readonly property bool plays: voice && sounds.playing === soundId
    readonly property real progress: plays && sounds.at && sounds.at.of_ms > 0 ? sounds.at.ms / sounds.at.of_ms : 0

    signal saveRequested()

    function toggle() {
        sounds.toggle(soundId, what)
    }

    // Gone from sight, and with it the button that stops it.
    Component.onDestruction: if (plays) sounds.stop()

    objectName: "fileCard"
    implicitWidth: 300
    implicitHeight: row.implicitHeight + 12
    radius: Theme.spacing.radiusSmall
    color: Theme.palette.backgroundMuted
    border.width: 1
    border.color: Theme.palette.borderSubtle

    RowLayout {
        id: row
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: 8
        anchors.rightMargin: 10
        spacing: Theme.spacing.small

        LogosIconButton {
            objectName: "playButton"
            visible: root.voice
            size: 32
            iconSize: 16
            iconSource: root.plays ? Icons.stop : Icons.play
            iconColor: Theme.palette.primary
            Accessible.name: root.plays ? "Stop" : "Play the voice message"
            onClicked: root.toggle()
        }
        Glyph {
            visible: !root.voice
            Layout.leftMargin: 6
            Layout.rightMargin: 4
            name: "clip"
            size: 18
            color: Theme.palette.textSecondary
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 4
            LogosText {
                objectName: "fileName"
                Layout.fillWidth: true
                elide: Text.ElideMiddle
                text: root.voice ? "Voice message" : Logic.clean(root.name) || "no name"
            }
            Rectangle {
                visible: root.voice
                Layout.fillWidth: true
                Layout.preferredHeight: 3
                radius: 1.5
                color: Theme.palette.borderTertiary
                Rectangle {
                    objectName: "playedBar"
                    width: parent.width * root.progress
                    height: parent.height
                    radius: 1.5
                    color: Theme.palette.primary
                }
            }
            LogosText {
                objectName: "fileAbout"
                color: Theme.palette.textTertiary
                font.pixelSize: 11
                text: !root.voice ? Logic.fileSize(root.bytes)
                    : (root.plays && root.sounds.at ? Logic.length(root.sounds.at.ms) + " of " : "") + Logic.length(root.duration)
            }
        }
        LogosLink {
            objectName: "saveFile"
            visible: root.savable && !root.voice
            text: "Save"
            onActivated: root.saveRequested()
        }
    }
}
