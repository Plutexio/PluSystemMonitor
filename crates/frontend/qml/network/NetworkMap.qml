import QtQuick
import QtQuick.Shapes
import PluSystemMonitor

// The world, with a line from this machine to every place it talks to.
// Scroll or pinch to zoom, drag to move, click a place to pick it.
Item {
    id: root

    /// `Monitor.networkMap`: home, places, countries, nowhere.
    property var map: ({})
    property string selectedPlace
    /// The next click says where this machine is.
    property bool choosingHome: false

    signal placeSelected(string key)
    signal homeChosen(real latitude, real longitude)
    signal homeCancelled()

    readonly property var world: JSON.parse(Geography.world())
    readonly property var home: map.home ?? null

    // The view: the point of the map in the middle, and how close it is.
    property real zoom: 1
    property real centerX: world.width / 2
    property real centerY: world.height / 2
    readonly property real maxZoom: 14
    readonly property real fit: Math.min(width / world.width, height / world.height)
    readonly property real mapScale: Math.max(0.01, fit * zoom)
    readonly property real originX: width / 2 - clampCenter(centerX, world.width, width) * mapScale
    readonly property real originY: height / 2 - clampCenter(centerY, world.height, height) * mapScale

    // Never past the edge, and centred along a side that fits whole.
    function clampCenter(center, size, room) {
        const half = room / 2 / mapScale
        return size <= 2 * half ? size / 2 : Math.max(half, Math.min(size - half, center))
    }

    function toView(x, y) {
        return Qt.point(originX + x * mapScale, originY + y * mapScale)
    }

    function zoomAt(point, factor) {
        glide.stop()
        const x = (point.x - originX) / mapScale
        const y = (point.y - originY) / mapScale
        zoom = Math.max(1, Math.min(maxZoom, zoom * factor))
        centerX = clampCenter(x - (point.x - width / 2) / mapScale, world.width, width)
        centerY = clampCenter(y - (point.y - height / 2) / mapScale, world.height, height)
    }

    function glideTo(x, y, closeness) {
        glide.stop()
        if (Appearance.performanceMode) {
            zoom = closeness
            centerX = x
            centerY = y
            return
        }
        glideX.to = x
        glideY.to = y
        glideZoom.to = closeness
        glide.start()
    }

    function zoomBy(factor) {
        glideTo(clampCenter(centerX, world.width, width), clampCenter(centerY, world.height, height),
                Math.max(1, Math.min(maxZoom, zoom * factor)))
    }

    function showAll() {
        glideTo(world.width / 2, world.height / 2, 1)
    }

    // As close as it gets with every place still in view.
    function showPlaces() {
        const points = [...(map.places ?? [])]
        if (home)
            points.push(home)
        if (points.length === 0)
            return showAll()
        const xs = points.map(p => p.x)
        const ys = points.map(p => p.y)
        const left = Math.min(...xs), right = Math.max(...xs)
        const top = Math.min(...ys), bottom = Math.max(...ys)
        // Room for the names and for how high the lines arch.
        const closeness = Math.min((width - 160) / Math.max(1, right - left),
                                   (height - 120) / Math.max(1, (bottom - top) + (right - left) * 0.12)) / fit
        glideTo((left + right) / 2, (top + bottom) / 2, Math.max(1, Math.min(6, closeness)))
    }

    // 0..1 for a rate: what a byte and what a gigabyte a second look like
    // is eight magnitudes apart, so by magnitude, from 100 B/s to 30 MB/s.
    function busy(rate) {
        return rate < 100 ? 0 : Math.min(1, 0.12 + 0.88 * Math.log(rate / 100) / Math.log(300000))
    }

    clip: true

    ParallelAnimation {
        id: glide
        NumberAnimation { id: glideX; target: root; property: "centerX"; duration: 600; easing.type: Easing.InOutCubic }
        NumberAnimation { id: glideY; target: root; property: "centerY"; duration: 600; easing.type: Easing.InOutCubic }
        NumberAnimation { id: glideZoom; target: root; property: "zoom"; duration: 600; easing.type: Easing.InOutCubic }
    }

    // Kept by key, so a place's line carries on when others come and go.
    ListModel {
        id: places
    }
    property var placeByKey: ({})

    onMapChanged: {
        const list = map.places ?? []
        const byKey = {}
        for (const place of list)
            byKey[place.key] = place
        placeByKey = byKey
        // Both are sorted by key.
        let i = 0
        for (const place of list) {
            while (i < places.count && places.get(i).key < place.key)
                places.remove(i)
            if (i >= places.count || places.get(i).key !== place.key)
                places.insert(i, { key: place.key })
            i++
        }
        if (i < places.count)
            places.remove(i, places.count - i)
        placeLabels()
    }

    // Which places are named and on which side: the busiest first, as long as
    // names don't collide.
    property var labelled: ({})

    function placeLabels() {
        // Keep off the machine itself.
        const at = home ? toView(home.x, home.y) : Qt.point(-100, -100)
        const taken = [{ x: at.x - 13, y: at.y - 13, width: 26, height: 26 }]
        const names = {}
        const fits = box => !taken.some(other => box.x < other.x + other.width && other.x < box.x + box.width
                                              && box.y < other.y + other.height && other.y < box.y + box.height)
        const candidates = (map.places ?? []).filter(place => !place.local)
        candidates.sort((a, b) => (b.key === selectedPlace) - (a.key === selectedPlace)
                               || (b.received + b.sent) - (a.received + a.sent) || (a.key < b.key ? -1 : 1))
        for (const place of candidates.slice(0, 40)) {
            const at = toView(place.x, place.y)
            const room = shortName(place).length * 7 + 10
            const box = { x: at.x + 8, y: at.y - 9, width: room, height: 18 }
            for (const side of ["right", "left"]) {
                box.x = side === "right" ? at.x + 8 : at.x - 8 - room
                if (box.x >= 0 && box.x + room < width && fits(box)) {
                    taken.push(box)
                    names[place.key] = side
                    break
                }
            }
        }
        labelled = names
    }

    function shortName(place) {
        return place.name.split(",")[0]
    }

    onMapScaleChanged: relabel.start()
    onWidthChanged: relabel.start()
    onSelectedPlaceChanged: placeLabels()

    Timer {
        id: relabel
        interval: 120
        onTriggered: root.placeLabels()
    }

    MouseArea {
        id: ground
        anchors.fill: parent
        cursorShape: root.choosingHome ? Qt.CrossCursor : undefined
        onClicked: mouse => {
            if (root.choosingHome) {
                const degrees = Geography.degreesAt((mouse.x - root.originX) / root.mapScale,
                                                    (mouse.y - root.originY) / root.mapScale)
                root.homeChosen(degrees.y, degrees.x)
            } else {
                root.placeSelected("")
            }
        }
        onDoubleClicked: mouse => {
            if (!root.choosingHome)
                root.zoomAt(Qt.point(mouse.x, mouse.y), 2)
        }
    }
    DragHandler {
        id: drag

        property point grabbed

        target: null
        cursorShape: active ? Qt.ClosedHandCursor : undefined
        onActiveChanged: {
            glide.stop()
            grabbed = Qt.point(root.clampCenter(root.centerX, root.world.width, root.width),
                               root.clampCenter(root.centerY, root.world.height, root.height))
        }
        onActiveTranslationChanged: {
            if (!active)
                return
            root.centerX = grabbed.x - activeTranslation.x / root.mapScale
            root.centerY = grabbed.y - activeTranslation.y / root.mapScale
        }
    }
    WheelHandler {
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        onWheel: event => root.zoomAt(point.position, Math.pow(1.0016, event.angleDelta.y))
    }
    PinchHandler {
        target: null
        onActiveScaleChanged: delta => root.zoomAt(centroid.position, delta)
    }

    // Land and night are kept as a picture, drawn anew only when the view or
    // a colour changes: hundreds of shapes are too many for every frame.
    Item {
        anchors.fill: parent
        layer.enabled: true

        Item {
            id: land

            x: root.originX
            y: root.originY
            width: root.world.width
            height: root.world.height
            transformOrigin: Item.TopLeft
            scale: root.mapScale

            // The globe's edge, for the sea to have one.
            Shape {
                anchors.fill: parent
                preferredRendererType: Shape.CurveRenderer

                ShapePath {
                    fillColor: Qt.alpha(Appearance.colors.onSurfaceVariant, 0.05)
                    strokeColor: "transparent"
                    strokeWidth: 0
                    PathPolyline {
                        path: {
                            const edge = []
                            for (let latitude = 84; latitude >= -57; latitude -= 3)
                                edge.push(Geography.pointAt(latitude, -180))
                            for (let latitude = -57; latitude <= 84; latitude += 3)
                                edge.push(Geography.pointAt(latitude, 180))
                            return edge
                        }
                    }
                }
            }

            // A shape per country: one of them all is more than Shape can take.
            // Those traffic goes to are tinted, the more the stronger.
            Repeater {
                model: root.world.countries

                Shape {
                    id: country

                    required property var modelData
                    readonly property real share: root.map.countries?.[modelData.code] ?? -1

                    anchors.fill: parent
                    preferredRendererType: Shape.CurveRenderer

                    ShapePath {
                        fillColor: country.share < 0 ? Appearance.colors.surfaceContainerHighest
                                 : Qt.tint(Appearance.colors.surfaceContainerHighest,
                                           Qt.alpha(Appearance.colors.network, 0.1 + 0.2 * country.share))
                        strokeColor: Appearance.colors.layer2
                        strokeWidth: 0.4
                        joinStyle: ShapePath.RoundJoin
                        PathSvg { path: country.modelData.path }
                    }
                }
            }

            // Where it is night now.
            Shape {
                id: night

                property list<point> shade

                // The sun is overhead at one point; it is dark a quarter turn away.
                function update() {
                    const now = new Date()
                    const radians = Math.PI / 180
                    const day = (now - Date.UTC(now.getUTCFullYear(), 0, 1)) / 86400000
                    const declination = -23.44 * Math.cos(2 * Math.PI * (day + 10) / 365.24) * radians
                    const angle = 2 * Math.PI * (day - 81) / 365.24
                    const minutes = 9.87 * Math.sin(2 * angle) - 7.53 * Math.cos(angle) - 1.5 * Math.sin(angle)
                    const hours = now.getUTCHours() + now.getUTCMinutes() / 60 + minutes / 60
                    const noon = (12 - hours) * 15
                    const edge = []
                    for (let longitude = -180; longitude <= 180; longitude += 3) {
                        const latitude = Math.atan(-Math.cos((longitude - noon) * radians) / Math.tan(declination)) / radians
                        edge.push(Geography.pointAt(Math.max(-57, Math.min(84, latitude)), longitude))
                    }
                    // The pole in winter is dark all day.
                    const pole = declination > 0 ? -57 : 84
                    for (let longitude = 180; longitude >= -180; longitude -= 20)
                        edge.push(Geography.pointAt(pole, longitude))
                    shade = edge
                }

                anchors.fill: parent
                preferredRendererType: Shape.CurveRenderer

                ShapePath {
                    fillColor: Qt.alpha(Appearance.colors.shadow, Appearance.colors.dark ? 0.22 : 0.1)
                    strokeColor: "transparent"
                    strokeWidth: 0
                    PathPolyline { path: night.shade }
                }

                Timer {
                    running: root.visible
                    interval: 60000
                    repeat: true
                    triggeredOnStart: true
                    onTriggered: night.update()
                }
            }
        }
    }

    // The lines, under every dot.
    Repeater {
        model: places

        NetworkArc {
            id: arc

            required property string key
            readonly property var place: root.placeByKey[key] ?? null
            readonly property bool picked: root.selectedPlace === key

            start: place ? root.toView(place.x, place.y) : Qt.point(0, 0)
            end: root.home ? root.toView(root.home.x, root.home.y) : start
            download: place ? root.busy(place.download) : 0
            upload: place ? root.busy(place.upload) : 0
            moving: !Appearance.reduceMotion
            opacity: root.selectedPlace === "" || picked ? 1 : 0.25
            lineColor: picked ? Qt.alpha(Appearance.colors.primary, 0.8)
                              : Qt.alpha(Appearance.colors.onSurfaceVariant, 0.35)

            Behavior on opacity {
                NumberAnimation { duration: Appearance.duration(200) }
            }
        }
    }

    Repeater {
        model: places

        Item {
            id: spot

            required property string key
            readonly property var place: root.placeByKey[key] ?? null
            readonly property bool picked: root.selectedPlace === key
            readonly property bool local: key === "local"
            readonly property point at: place ? root.toView(place.x, place.y) : Qt.point(0, 0)
            readonly property real bytes: place ? place.received + place.sent : 0
            // By magnitude again: 1 KB is a speck, 1 GB is a good blob.
            readonly property real size: 7 + Math.min(11, Math.max(0, Math.log10(Math.max(1, bytes)) - 3) * 1.8)

            visible: place !== null && !local
            x: at.x
            y: at.y
            z: hover.hovered || picked ? 2 : 1
            opacity: root.selectedPlace === "" || picked || hover.hovered ? 1 : 0.4

            Rectangle {
                anchors.centerIn: parent
                width: spot.size + 10
                height: width
                radius: width / 2
                color: Qt.alpha(dot.color, hover.hovered || spot.picked ? 0.4 : 0.2)
            }
            Rectangle {
                id: dot
                anchors.centerIn: parent
                width: spot.size
                height: width
                radius: width / 2
                color: spot.picked ? Appearance.colors.primary : Appearance.colors.network

                Behavior on width {
                    enabled: !Appearance.performanceMode
                    Bounce {}
                }
            }
            StyledText {
                x: root.labelled[spot.key] === "left" ? -width - spot.size / 2 - 6 : spot.size / 2 + 6
                anchors.verticalCenter: parent.verticalCenter
                visible: root.labelled[spot.key] !== undefined || hover.hovered || spot.picked
                text: spot.place ? root.shortName(spot.place) : ""
                font.pixelSize: Appearance.fontSize.smaller
                font.weight: spot.picked ? Font.DemiBold : Font.Medium
                style: Text.Outline
                styleColor: Qt.alpha(Appearance.colors.layer2, 0.85)
            }

            Item {
                anchors.centerIn: parent
                width: Math.max(24, spot.size + 10)
                height: width

                HoverHandler {
                    id: hover
                    enabled: !root.choosingHome
                    cursorShape: Qt.PointingHandCursor
                }
                TapHandler {
                    enabled: !root.choosingHome
                    gesturePolicy: TapHandler.ReleaseWithinBounds
                    onTapped: root.placeSelected(spot.picked ? "" : spot.key)
                }
                Loader {
                    anchors.fill: parent
                    active: hover.hovered && spot.place !== null
                    sourceComponent: StyledToolTip {
                        visible: true
                        delay: 150
                        timeout: -1
                        text: {
                            const place = spot.place
                            if (!place)
                                return ""
                            const lines = [place.name]
                            if (place.owners)
                                lines.push(place.owners)
                            if (place.networks)
                                lines.push(qsTr("On %1").arg(place.networks))
                            lines.push(place.uncounted ? qsTr("UDP only: the kernel doesn't count it")
                                                       : "↓ " + Format.speed(place.download) + "   ↑ " + Format.speed(place.upload))
                            if (place.rtt !== null)
                                lines.push(qsTr("%1 round trip").arg(Format.latency(place.rtt)))
                            return lines.join("\n")
                        }
                    }
                }
            }
        }
    }

    // This machine, on a shape of its own.
    Item {
        id: homeSpot

        readonly property var local: root.placeByKey["local"] ?? null
        readonly property point at: root.home ? root.toView(root.home.x, root.home.y) : Qt.point(0, 0)

        visible: root.home !== null
        x: at.x
        y: at.y
        z: 3

        ShapeIcon {
            anchors.centerIn: parent
            size: 24
            iconSize: 14
            shape: "cookie9"
            symbol: "home"
            color: root.selectedPlace === "local" ? Appearance.colors.primary : Appearance.colors.primaryContainer
            iconColor: root.selectedPlace === "local" ? Appearance.colors.onPrimary : Appearance.colors.onPrimaryContainer
            hovered: homeHover.hovered

            HoverHandler {
                id: homeHover
                enabled: !root.choosingHome
                cursorShape: homeSpot.local ? Qt.PointingHandCursor : undefined
            }
            TapHandler {
                enabled: !root.choosingHome && homeSpot.local !== null
                gesturePolicy: TapHandler.ReleaseWithinBounds
                onTapped: root.placeSelected(root.selectedPlace === "local" ? "" : "local")
            }
            Loader {
                anchors.fill: parent
                active: homeHover.hovered
                sourceComponent: StyledToolTip {
                    visible: true
                    delay: 150
                    text: {
                        const lines = [root.home && root.home.name ? qsTr("This machine · %1").arg(root.home.name)
                                                                   : qsTr("This machine")]
                        if (homeSpot.local) {
                            const count = homeSpot.local.connections
                            lines.push(count === 1 ? qsTr("1 connection on the local network")
                                                   : qsTr("%1 connections on the local network").arg(count))
                            lines.push("↓ " + Format.speed(homeSpot.local.download) + "   ↑ " + Format.speed(homeSpot.local.upload))
                        }
                        return lines.join("\n")
                    }
                }
            }
        }
    }

    // While choosing where home is.
    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        y: 16
        width: hint.width + 24
        height: 44
        radius: height / 2
        visible: root.choosingHome
        color: Appearance.colors.primaryContainer
        z: 5

        Row {
            id: hint
            anchors.centerIn: parent
            spacing: 10

            StyledText {
                anchors.verticalCenter: parent.verticalCenter
                leftPadding: 8
                text: qsTr("Click where this machine is")
                color: Appearance.colors.onPrimaryContainer
                font.weight: Font.DemiBold
            }
            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                symbol: "close"
                size: 32
                iconSize: 18
                iconColor: Appearance.colors.onPrimaryContainer
                tooltip: qsTr("Cancel")
                onClicked: root.homeCancelled()
            }
        }
    }
}
