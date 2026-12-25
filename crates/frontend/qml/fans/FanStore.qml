import QtQuick
import PluSystemMonitor

// The connected machine's fan control, as its daemon keeps it: the settings
// (curves, and what each fan follows), the fans its helper offers, and
// whether the helper is there.
//
// Fan edits apply at once here and reach the daemon a moment later, in one
// go. Curve edits are a draft until `saveCurves()`: shaping a curve takes a
// while, and half-dragged points shouldn't drive real fans.
QtObject {
    id: root

    required property Monitor monitor
    /// Daemon answered at least once since connecting.
    property bool loaded: false
    /// The daemon knows of fan control (version 7 and up).
    property bool supported: true
    /// As the daemon has it, with fan edits (and curves being saved) on their way there.
    property var saved: ({ interval_ms: 3000, curves: [], fans: {} })
    /// Curve edits not saved yet, or null.
    property var draftCurves: null
    /// The machine (certificate fingerprint) the draft was made on.
    property string draftMachine: ""
    /// The curves sent by `saveCurves()`, until the daemon answers: put back
    /// as the draft if it refuses them.
    property var sentCurves: null
    /// What the pages show: the saved settings with the draft curves.
    readonly property var settings: draftCurves === null ? saved : Object.assign({}, saved, { curves: draftCurves })
    readonly property bool curvesDirty: draftCurves !== null && JSON.stringify(draftCurves) !== JSON.stringify(saved.curves)
    readonly property bool savingCurves: sentCurves !== null
    /// What each answer on its way answers, oldest first: "get", "fans" or
    /// "curves". The daemon answers in order, one answer per request.
    property var awaiting: []
    /// `[{ id, name, device, rpm_source, percent, min_percent }]`
    property var outputs: []
    property var status: ({ helper: false, problem: "" })
    /// `{ id: { id, name, percent, input, problem } }`, as of the latest sample.
    readonly property var states: {
        const list = JSON.parse(monitor.fanStates)
        const map = {}
        for (const state of list)
            map[state.id] = state
        return map
    }
    readonly property bool usable: monitor.connected && supported && status.helper

    signal failed(string message)
    /// The daemon took the curves `saveCurves()` sent.
    signal curvesSaved()

    readonly property var modes: [
        { id: "highest", name: qsTr("Hottest") },
        { id: "average", name: qsTr("Average") },
        { id: "lowest", name: qsTr("Coolest") },
        { id: "first", name: qsTr("First") }
    ]

    function refresh() {
        supported = monitor.requestFans()
        if (supported)
            awaiting = awaiting.concat(["get"])
        else
            loaded = true
    }

    function send(kind) {
        monitor.saveFans(JSON.stringify(saved))
        awaiting = awaiting.concat([kind])
    }

    function copy(value) {
        return JSON.parse(JSON.stringify(value))
    }

    /// Changes a copy of the saved settings with `update`, keeps it, and sends it soon.
    function editSaved(update) {
        const next = copy(saved)
        update(next)
        saved = next
        saveTimer.restart()
    }

    /// Changes a copy of the curves (the draft, or the saved ones) with `update`.
    function editDraft(update) {
        const next = copy(draftCurves ?? saved.curves)
        update(next)
        if (draftCurves === null)
            draftMachine = monitor.fingerprint
        draftCurves = next
    }

    /// Sends the draft curves. `curvesSaved` or `failed` follows.
    function saveCurves() {
        if (draftCurves === null || savingCurves)
            return
        sentCurves = draftCurves
        saved = Object.assign({}, saved, { curves: draftCurves })
        draftCurves = null
        saveTimer.stop()
        send("curves")
    }

    function discardCurves() {
        draftCurves = null
    }

    function fan(id) {
        return settings.fans[id] ?? { mode: "auto", percent: 50, curve: "", min: 20, max: 100, allow_stop: false }
    }

    function editFan(id, update) {
        editSaved(s => {
            const fan = Object.assign(root.fan(id), s.fans[id] ?? {})
            update(fan)
            s.fans[id] = fan
        })
        // A fan can't follow a curve the daemon doesn't have.
        const fan = saved.fans[id]
        if (fan.mode === "curve" && !saved.curves.some(c => c.id === fan.curve))
            saveCurves()
    }

    function curve(id) {
        return settings.curves.find(c => c.id === id) ?? null
    }

    function editCurve(id, update) {
        editDraft(curves => {
            const curve = curves.find(c => c.id === id)
            if (curve)
                update(curve)
        })
    }

    /// A new curve on `sources`, in the draft; returns its ID.
    function addCurve(name, sources) {
        const used = settings.curves.map(c => parseInt((c.id.split(".")[1]) || "0") || 0)
        const id = "curve." + (Math.max(0, ...used) + 1)
        editDraft(curves => curves.push({
            id: id,
            name: name,
            sources: sources,
            combine: "highest",
            points: [[30, 25], [50, 35], [70, 60], [85, 100]],
            hysteresis: 2,
            average_secs: 0,
            step_up: 0,
            step_down: 5
        }))
        return id
    }

    /// At once, not in the draft: fans that followed it go back to the firmware.
    function removeCurve(id) {
        if (draftCurves !== null)
            draftCurves = draftCurves.filter(c => c.id !== id)
        if (!saved.curves.some(c => c.id === id))
            return
        editSaved(s => {
            s.curves = s.curves.filter(c => c.id !== id)
            for (const fanId in s.fans) {
                if (s.fans[fanId].mode === "curve" && s.fans[fanId].curve === id)
                    s.fans[fanId].mode = "auto"
            }
        })
    }

    function fansFollowing(curveId) {
        return outputs.filter(o => {
            const fan = settings.fans[o.id]
            return fan && fan.mode === "curve" && fan.curve === curveId
        })
    }

    function outputName(id) {
        const label = settings.fans[id]?.label
        if (label)
            return label
        return outputs.find(o => o.id === id)?.name ?? id
    }

    // The same arithmetic as the daemon (plusysmon_protocol::fans), for
    // showing where a curve stands now.
    function speedAt(points, input) {
        if (!points.length)
            return 100
        if (input <= points[0][0])
            return points[0][1]
        for (let i = 1; i < points.length; i++) {
            const [x0, y0] = points[i - 1]
            const [x1, y1] = points[i]
            if (input <= x1)
                return x1 <= x0 ? y1 : y0 + (y1 - y0) * (input - x0) / (x1 - x0)
        }
        return points[points.length - 1][1]
    }

    function combine(mode, values) {
        if (!values.length)
            return null
        switch (mode) {
        case "average": return values.reduce((a, b) => a + b, 0) / values.length
        case "highest": return Math.max(...values)
        case "lowest": return Math.min(...values)
        case "sum": return values.reduce((a, b) => a + b, 0)
        }
        return values[0]
    }

    /// A curve's input now, from the latest sample (unaveraged). Read inside a
    /// binding that touches `monitor.revision`.
    function inputOf(curve) {
        if (!curve)
            return null
        const values = Sources.read(monitor, curve.sources).filter(s => s.available).map(s => s.value)
        return combine(curve.combine, values)
    }

    /// The links a virtual sensor has on the connected machine:
    /// `{ sources, mode }`, or null.
    function expandVirtual(virtualSensors, id) {
        const sensor = (virtualSensors.sensors ?? []).find(s => s.id === id)
        if (!sensor)
            return null
        const binding = sensor.bindings.find(b => b.machine && b.machine === monitor.fingerprint)
                     ?? sensor.bindings.find(b => b.machine === "")
        return binding ? { sources: binding.sources.slice(), mode: sensor.mode, name: sensor.name } : null
    }

    property Timer saveTimer: Timer {
        interval: 500
        onTriggered: root.send("fans")
    }

    // Uncontrolled fans' speeds and the helper's state change behind our back.
    property Timer pollTimer: Timer {
        running: root.monitor.connected && root.supported
        interval: 5000
        repeat: true
        onTriggered: root.refresh()
    }

    property Connections connections: Connections {
        target: root.monitor
        function onFansReceived(json) {
            const reply = JSON.parse(json)
            const kind = root.awaiting.length ? root.awaiting[0] : "get"
            root.awaiting = root.awaiting.slice(1)
            if (reply.error)
                root.failed(reply.error)
            if (kind === "curves") {
                if (reply.error) {
                    // Refused: back to editing them, unless there's a newer draft.
                    if (root.draftCurves === null) {
                        root.draftCurves = root.sentCurves
                        root.draftMachine = root.monitor.fingerprint
                    }
                } else {
                    root.curvesSaved()
                }
                root.sentCurves = null
            }
            // Edits still on their way win over what the daemon had.
            if (!root.saveTimer.running && !root.awaiting.some(k => k !== "get"))
                root.saved = reply.settings
            root.outputs = reply.outputs
            root.status = reply.status
            root.loaded = true
        }
        function onConnectedChanged() {
            root.loaded = false
            root.outputs = []
            root.status = { helper: false, problem: "" }
            root.awaiting = []
            root.sentCurves = null
            root.saveTimer.stop()
            if (root.monitor.connected) {
                // A draft is for the machine it was made on.
                if (root.draftMachine !== root.monitor.fingerprint)
                    root.draftCurves = null
                root.refresh()
            }
        }
    }
}
