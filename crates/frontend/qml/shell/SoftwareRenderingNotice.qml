import QtQuick
import PluSystemMonitor

// A bar along the window's bottom while the processor draws in the GPU's
// place: why nothing moves, and what usually helps. Closed, it stays so until
// the app starts again.
Rectangle {
    id: root

    property bool softwareRendering: false
    property bool dismissed: false

    implicitHeight: Math.max(40, message.implicitHeight + 16)
    visible: softwareRendering && !dismissed
    radius: Appearance.rounding.normal
    color: Appearance.colors.secondaryContainer

    ShapeIcon {
        id: icon
        x: 12
        anchors.verticalCenter: parent.verticalCenter
        size: 28
        iconSize: 16
        shape: "softBoom"
        keepsShape: true
        symbol: "warning"
        color: Appearance.colors.error
        iconColor: Appearance.colors.onError
    }

    StyledText {
        id: message
        anchors.left: icon.right
        anchors.leftMargin: 12
        anchors.right: close.left
        anchors.rightMargin: 12
        anchors.verticalCenter: parent.verticalCenter
        text: qsTr("No GPU acceleration, so animations are off to spare the processor. After a graphics driver update, restarting the computer brings it back.")
        color: Appearance.colors.onSecondaryContainer
        font.pixelSize: Appearance.fontSize.smallie
        wrapMode: Text.Wrap
    }

    IconButton {
        id: close
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        symbol: "close"
        size: 32
        iconSize: 20
        iconColor: Appearance.colors.onSecondaryContainer
        tooltip: qsTr("Dismiss")
        onClicked: root.dismissed = true
    }
}
