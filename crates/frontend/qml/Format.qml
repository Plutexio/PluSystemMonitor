pragma Singleton
import QtQuick

// Turning numbers into text the same way everywhere.
QtObject {
    function bytes(value) {
        const units = ["B", "KiB", "MiB", "GiB", "TiB"]
        let i = 0
        while (value >= 1024 && i < units.length - 1) {
            value /= 1024
            i++
        }
        return value.toFixed(i >= 3 ? 1 : 0) + " " + units[i]
    }

    // A network rate where there's room for a zero.
    function speed(value) {
        return bytes(Math.max(0, value)) + "/s"
    }

    // Milliseconds: "0.4 ms", "23 ms".
    function latency(ms) {
        return ms.toFixed(ms < 10 ? 1 : 0) + " ms"
    }

    // Disk and network rates in lists: negative means "not readable", zero is left blank to cut noise.
    function rate(value) {
        if (value < 0)
            return "—"
        return value === 0 ? "" : bytes(value) + "/s"
    }

    // A data source's value in its unit (see metrics.rs `Unit`).
    function metric(value, unit) {
        switch (unit) {
        case "percent": return value.toFixed(value < 10 ? 1 : 0) + "%"
        case "bytes": return bytes(value)
        case "celsius": return temperature(value)
        case "watts": return watts(value)
        case "megahertz": return Math.round(value) + " MHz"
        case "volts": return value.toFixed(3) + " V"
        case "rpm": return Math.round(value) + " RPM"
        case "amps": return value.toFixed(2) + " A"
        case "seconds": return duration(value * 1000)
        case "rate": return speed(value)
        }
        return value.toFixed(1)
    }

    function temperature(celsius) {
        return Math.round(celsius) + " °C"
    }

    function watts(value) {
        return Math.round(value) + " W"
    }

    // "NVIDIA GeForce RTX 5070 Ti" → "RTX 5070 Ti": the vendor is implied.
    function gpuName(name) {
        return name.replace(/^(NVIDIA )?(GeForce )?|^AMD (Radeon )?/, "") || name
    }

    function processState(letter) {
        switch (letter) {
        case "R": return "Running"
        case "S": return "Sleeping"
        case "D": return "Waiting on I/O"
        case "T": return "Paused"
        case "t": return "Traced"
        case "Z": return "Zombie"
        case "I": return "Idle"
        case "X": return "Dead"
        default: return letter
        }
    }

    // CPU time the way top counts it: "12.3 s", "4:05", "1:04:05" (hours
    // keep counting past a day, so busy daemons compare at a glance).
    function cpuTime(ms) {
        const s = Math.max(0, ms) / 1000
        if (s < 60)
            return s.toFixed(1) + " s"
        const whole = Math.floor(s)
        const pad = n => String(n).padStart(2, "0")
        const minutes = Math.floor(whole / 60) % 60
        const hours = Math.floor(whole / 3600)
        return hours > 0 ? hours + ":" + pad(minutes) + ":" + pad(whole % 60)
                         : minutes + ":" + pad(whole % 60)
    }

    // "3 h 12 min", "45 s", "2 d 4 h": the two largest units are enough.
    function duration(ms) {
        let s = Math.max(0, Math.floor(ms / 1000))
        const parts = [[86400, "d"], [3600, "h"], [60, "min"], [1, "s"]]
        const out = []
        for (const [size, unit] of parts) {
            if (s >= size || (unit === "s" && out.length === 0)) {
                out.push(Math.floor(s / size) + " " + unit)
                s %= size
            }
            if (out.length === 2)
                break
        }
        return out.join(" ")
    }
}
