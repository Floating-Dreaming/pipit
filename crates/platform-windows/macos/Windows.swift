import AppKit
import ApplicationServices

// Retain AX references, never rely on a window's ordinal or title when acting.
// The snapshot is refreshed only when the launcher/window page is shown.
private struct Entry {
    let app: NSRunningApplication
    let window: AXUIElement?
    var original: CGRect?
}
private let lock = NSLock()
private let scanLock = NSLock()
private var snapshot: [Int: Entry] = [:]
private var nextID = 1
private var lastFront: pid_t = 0

private func attr(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success else { return nil }
    return value
}

private func windows(_ pid: pid_t) -> [AXUIElement] {
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.15)
    var result: CFArray?
    guard AXUIElementCopyAttributeValues(app, kAXWindowsAttribute as CFString, 0, 64, &result) == .success
    else { return [] }
    return result as? [AXUIElement] ?? []
}

@_cdecl("pipit_ax_trusted")
func trusted() -> Bool { AXIsProcessTrusted() }

@_cdecl("pipit_front")
func foreground() -> Int {
    let front = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
    lock.lock()
    defer { lock.unlock() }
    if front > 0 && front != getpid() { lastFront = front }
    return Int(lastFront)
}

typealias WindowSink = @convention(c) (UnsafeMutableRawPointer, Int, Int32, UnsafePointer<CChar>, UnsafePointer<CChar>) -> Void

@_cdecl("pipit_windows")
func enumerate(_ context: UnsafeMutableRawPointer, _ limit: Int, _ sink: WindowSink) {
    autoreleasepool {
        scanLock.lock()
        defer { scanLock.unlock() }
        let current = foreground()
        let permitted = trusted()
        let apps = NSWorkspace.shared.runningApplications.filter {
            $0.activationPolicy == .regular && !$0.isTerminated && $0.processIdentifier != getpid()
        }.sorted { ($0.processIdentifier != current ? 1 : 0) < ($1.processIdentifier != current ? 1 : 0) }
        lock.lock()
        let old = snapshot
        lock.unlock()
        var fresh: [Int: Entry] = [:]
        let deadline = ProcessInfo.processInfo.systemUptime + 2
        for app in apps.prefix(128) {
            let pid = app.processIdentifier
            let name = app.localizedName ?? "App \(pid)"
            if fresh.count >= limit || ProcessInfo.processInfo.systemUptime > deadline { break }
            let items: [AXUIElement?] = permitted ? windows(pid) : [nil]
            for element in items {
                if fresh.count >= limit || ProcessInfo.processInfo.systemUptime > deadline { break }
                var title = name
                if let el = element {
                    AXUIElementSetMessagingTimeout(el, 0.2)
                    if let value = attr(el, kAXTitleAttribute) as? String, !value.isEmpty {
                        title = String(value.prefix(512))
                    }
                }
                let existing = old.first { _, entry in
                    guard entry.app.isEqual(app) else { return false }
                    if let a = entry.window, let b = element { return CFEqual(a,b) }
                    return entry.window == nil && element == nil
                }
                let key = existing?.key ?? nextID
                if existing == nil { nextID += 1 }
                fresh[key] = Entry(app: app, window: element, original: nil)
                title.withCString { t in name.withCString { n in sink(context, key, pid, t, n) } }
            }
        }
        lock.lock()
        for key in Array(fresh.keys) { fresh[key]?.original = snapshot[key]?.original }
        snapshot = fresh
        lock.unlock()
    }
}

private func frame(_ el: AXUIElement) -> CGRect? {
    guard let p = attr(el,kAXPositionAttribute), let s = attr(el,kAXSizeAttribute),
          CFGetTypeID(p) == AXValueGetTypeID(), CFGetTypeID(s) == AXValueGetTypeID()
    else { return nil }
    var rect = CGRect.zero
    guard AXValueGetValue(p as! AXValue, .cgPoint, &rect.origin),
          AXValueGetValue(s as! AXValue, .cgSize, &rect.size), !rect.isEmpty else { return nil }
    return rect
}

// AX coordinates start at the top left of the primary screen. Use visibleFrame
// so a layout never deliberately overlaps the Dock or the menu bar.
private func workArea(_ rect: CGRect) -> CGRect? {
    let screens = NSScreen.screens
    guard let primary = screens.first else { return nil }
    return screens.map { screen in
        let r = screen.visibleFrame
        return CGRect(x: r.minX, y: primary.frame.maxY - r.maxY, width: r.width, height: r.height)
    }.max {
        let a = $0.intersection(rect), b = $1.intersection(rect)
        return a.width * a.height < b.width * b.height
    }
}

func layoutRect(_ op: Int32, _ rect: CGRect, _ area: CGRect) -> CGRect {
    let half = floor(area.width/2), top = floor(area.height/2)
    switch op {
    case 4,5,6,7:
        let left = op == 4 || op == 6
        return CGRect(x: left ? area.minX : area.minX + half, y: area.minY,
                      width: left ? half : area.width-half, height: op < 6 ? area.height : top)
    case 8:
        let w = min(rect.width, area.width), h = min(rect.height, area.height)
        return CGRect(x: floor(area.midX-w/2), y: floor(area.midY-h/2), width: w, height: h)
    default: return area
    }
}

private func place(_ element: AXUIElement, _ rect: CGRect) -> Bool {
    var point = rect.origin, size = rect.size
    guard let pos = AXValueCreate(.cgPoint, &point), let dimensions = AXValueCreate(.cgSize, &size)
    else { return false }
    // Some apps constrain the position using the old size, others the reverse.
    _ = AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, dimensions)
    let moved = AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, pos)
    let sized = AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, dimensions)
    return moved == .success && (sized == .success || frame(element)?.size == rect.size)
}

@_cdecl("pipit_window_action")
func windowAction(_ key: Int, _ op: Int32) -> Int32 {
    autoreleasepool {
        lock.lock()
        let entry = snapshot[key]
        lock.unlock()
        guard let entry, !entry.app.isTerminated else { return 1 }
        if op == 0 {
            if let el = entry.window {
                _ = AXUIElementSetAttributeValue(el, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
                guard AXUIElementPerformAction(el, kAXRaiseAction as CFString) == .success else { return 1 }
            }
            return entry.app.activate(options: [.activateIgnoringOtherApps]) ? 0 : 1
        }
        guard trusted() else { return 2 }
        guard let el = entry.window, Thread.isMainThread else { return 1 }
        if op == 2 {
            if (attr(el, kAXMinimizedAttribute) as? Bool) == true { return 0 }
            if let button = attr(el, kAXMinimizeButtonAttribute),
               CFGetTypeID(button) == AXUIElementGetTypeID(),
               AXUIElementPerformAction(button as! AXUIElement, kAXPressAction as CFString) == .success {
                return 0
            }
            return AXUIElementSetAttributeValue(el, kAXMinimizedAttribute as CFString, kCFBooleanTrue) == .success ? 0 : 3
        }
        if (attr(el,"AXFullScreen") as? Bool) == true { return 4 }
        if (attr(el,kAXMinimizedAttribute) as? Bool) == true {
            guard AXUIElementSetAttributeValue(el, kAXMinimizedAttribute as CFString, kCFBooleanFalse) == .success else { return 3 }
        }
        if op == 3 && entry.original == nil {
            _ = AXUIElementPerformAction(el, kAXRaiseAction as CFString)
            _ = entry.app.activate(options: [.activateIgnoringOtherApps])
            return 0
        }
        guard let rect = frame(el), let area = workArea(rect) else { return 1 }
        let target = op == 3 ? (entry.original ?? rect) : layoutRect(op, rect, area)
        guard place(el, target) else { return 3 }
        lock.lock()
        snapshot[key]?.original = op == 3 ? nil : (entry.original ?? rect)
        lock.unlock()
        _ = AXUIElementPerformAction(el, kAXRaiseAction as CFString)
        _ = entry.app.activate(options: [.activateIgnoringOtherApps])
        return 0
    }
}
