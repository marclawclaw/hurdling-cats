import QtQuick

import Logos.Theme
import Logos.Controls

import "logic.js" as Logic

// One picture, no larger than `room` and no larger than it is. Its place is kept while it loads.
Item {
    id: root

    required property var pictures
    // See Pictures.show. Null shows nothing.
    property var what: null
    // As the sender says, or 0.
    property size size: Qt.size(0, 0)
    property size room: Qt.size(360, 280)
    property string name: ""
    property bool clickable: false

    readonly property var got: what ? pictures.got[what.id] || null : null
    readonly property bool failed: !!got && got.error !== "" || image.status === Image.Error
    readonly property bool ready: image.status === Image.Ready
    readonly property size fitted: Logic.fit(size.width > 0 && size.height > 0 ? size
                                             : ready ? Qt.size(image.implicitWidth, image.implicitHeight) : Qt.size(0, 0), room)

    signal clicked()

    property string _showing: ""
    function _follow() {
        var before = _showing
        _showing = what ? what.id : ""
        if (_showing === before)
            return
        if (what)
            pictures.show(what)
        if (before)
            pictures.hide(before)
    }
    onWhatChanged: _follow()
    Component.onCompleted: _follow()
    Component.onDestruction: if (_showing) pictures.hide(_showing)

    objectName: "picture"
    implicitWidth: failed ? Math.min(room.width, Math.max(fitted.width, 220)) : fitted.width
    implicitHeight: failed ? Math.max(fitted.height, problem.implicitHeight + 24) : fitted.height
    Accessible.role: Accessible.Graphic
    Accessible.name: "Picture " + name

    Rectangle {
        anchors.fill: parent
        visible: !root.ready
        radius: Theme.spacing.radiusSmall
        color: Theme.palette.backgroundMuted
        border.width: 1
        border.color: Theme.palette.borderSubtle
    }
    Image {
        id: image
        objectName: "pictureImage"
        anchors.fill: parent
        visible: !root.failed
        source: root.got ? root.got.source : ""
        // Basecamp decodes at this size. Asking for a size that follows the picture's own would decode twice.
        sourceSize: Qt.size(Math.ceil(root.room.width * Screen.devicePixelRatio), Math.ceil(root.room.height * Screen.devicePixelRatio))
        fillMode: Image.PreserveAspectFit
        asynchronous: true
        // Basecamp keeps what it decoded.
        cache: false
        smooth: true
        mipmap: true
    }
    LogosSpinner {
        id: spinner
        property bool late: false
        readonly property bool waiting: !!root.what && !root.failed && !root.ready
        anchors.centerIn: parent
        width: Math.min(20, parent.height - 4)
        height: width
        visible: waiting && late
        running: visible
        onWaitingChanged: late = false
        Timer { running: spinner.waiting; interval: 300; onTriggered: spinner.late = true }
    }
    HoverHandler { enabled: root.clickable && root.ready; cursorShape: Qt.PointingHandCursor }
    TapHandler { enabled: root.clickable && root.ready; onTapped: root.clicked() }

    Column {
        id: problem
        objectName: "pictureProblem"
        anchors.centerIn: parent
        width: parent.width - 24
        visible: root.failed
        spacing: 4
        LogosText {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            color: Theme.palette.textSecondary
            font.pixelSize: Theme.typography.secondaryText
            text: "Couldn't show the picture" + (root.got && root.got.error ? ": " + Logic.clean(root.got.error) : "")
        }
        LogosLink {
            objectName: "pictureAgain"
            anchors.horizontalCenter: parent.horizontalCenter
            visible: !!root.what && !root.what.image
            text: "Try again"
            labelItem.font.pixelSize: Theme.typography.secondaryText
            onActivated: root.pictures.again(root.what.id)
        }
    }
}
