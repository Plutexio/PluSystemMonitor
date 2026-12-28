import QtQuick
import QtQuick.Shapes
import PluSystemMonitor

// One line on the map, from a place to this machine, with packets running
// along it both ways. All of the motion is on the graphics card: nothing here
// is evaluated per frame.
ShaderEffect {
    id: root

    property point start
    property point end
    /// 0..1 each: nothing runs at 0.
    property real download: 0
    property real upload: 0
    /// Whether packets may move at all.
    property bool moving: true

    readonly property real distance: Math.hypot(end.x - start.x, end.y - start.y)
    // Up and over, like a flight; short hops hardly rise.
    readonly property point bend: Qt.point((start.x + end.x) / 2,
                                           (start.y + end.y) / 2 - Math.min(distance * 0.32, 170))
    readonly property real halfWidth: 6
    readonly property real cells: Math.max(1, Math.round(distance / 60))
    readonly property real speed: 9
    readonly property color downloadColor: Appearance.colors.network
    readonly property color uploadColor: Appearance.colors.swap
    property color lineColor: Qt.alpha(Appearance.colors.onSurfaceVariant, 0.3)
    property real time: 0.4

    anchors.fill: parent
    visible: distance > 3
    mesh: GridMesh { resolution: Qt.size(40, 1) }
    vertexShader: "qrc:/shaders/network_arc.vert.qsb"
    fragmentShader: "qrc:/shaders/network_arc.frag.qsb"

    Behavior on download {
        enabled: !Appearance.reduceMotion
        NumberAnimation { duration: 500 }
    }
    Behavior on upload {
        enabled: !Appearance.reduceMotion
        NumberAnimation { duration: 500 }
    }

    // Without a graphics card there are no shaders; the line at least shows.
    Loader {
        anchors.fill: parent
        active: root.GraphicsInfo.api === GraphicsInfo.Software
        sourceComponent: Shape {
            ShapePath {
                strokeColor: root.lineColor
                strokeWidth: 1.4
                fillColor: "transparent"
                startX: root.start.x
                startY: root.start.y
                PathQuad {
                    x: root.end.x
                    y: root.end.y
                    controlX: root.bend.x
                    controlY: root.bend.y
                }
            }
        }
    }

    UniformAnimator on time {
        running: root.moving && root.visible && (root.download > 0 || root.upload > 0)
        from: 0
        to: 1
        duration: 6500
        loops: Animation.Infinite
    }
}
