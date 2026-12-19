// Run "make demo" from the repository root on macOS.
import AppKit

let files = FileManager.default
let home = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
try files.createDirectory(at: home, withIntermediateDirectories: true)
defer { try? files.removeItem(at: home) }
let binary = files.currentDirectoryPath + "/target/release/agyq"

@discardableResult
func run(_ arguments: [String], input: Data = Data(), tty: Bool = false) throws -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: tty ? "/usr/bin/script" : binary)
    process.arguments = (tty ? ["-q", "/dev/null", binary] : []) + arguments
    process.environment = ["HOME": home.path, "PATH": home.path + ":/usr/bin:/bin",
                           "TERM": "xterm-256color", "COLORTERM": "truecolor", "COLUMNS": "112"]
    let stdin = Pipe(), stdout = Pipe()
    process.standardInput = stdin
    process.standardOutput = stdout
    try process.run()
    stdin.fileHandleForWriting.write(input)
    // Leave the terminal open so script(1) never echoes a synthetic EOF.
    if !tty { stdin.fileHandleForWriting.closeFile() }
    let result = stdout.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    precondition(process.terminationStatus == 0)
    return String(decoding: result, as: UTF8.self).replacingOccurrences(of: "\r", with: "")
}

let mock = home.appendingPathComponent("agy")
try "#!/bin/sh\necho 'Signed in as alex@example.com'\n".write(to: mock, atomically: true, encoding: .utf8)
try files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: mock.path)

let examples = [
    ("alex", "Google AI Ultra", 0, [38, 58, 12, 27], [116, 3860, 190, 3860]),
    ("river", "Google AI Pro", 23, [76, 94, 0, 43], [42, 3210, 0, 3210]),
    ("sam", "Google AI Pro", 73, [8, 24, 0, 0], [206, 7120, 0, 0])
]
for (name, tier, age, used, minutes) in examples {
    let email = name + "@example.com"
    try run(["add", email])
    var quota = [String: [String: Any]]()
    for (index, key) in ["gemini-5h", "gemini-weekly", "3p-5h", "3p-weekly"].enumerated() {
        quota[key] = ["remaining_fraction": 1 - Double(used[index]) / 100]
        if minutes[index] > 0 { quota[key]?["reset_in_seconds"] = minutes[index] * 60 }
    }
    let event: [String: Any] = ["email": email, "plan_tier": tier, "quota": quota]
    try run(["capture"], input: JSONSerialization.data(withJSONObject: event))
    let cache = home.appendingPathComponent("Library/Caches/agyq")
    for path in try files.contentsOfDirectory(at: cache, includingPropertiesForKeys: nil)
        where path.pathExtension == "json" {
        guard var data = try JSONSerialization.jsonObject(with: Data(contentsOf: path)) as? [String: Any],
              data["email"] as? String == email else { continue }
        data["observed"] = Date().timeIntervalSince1970 - Double(age * 60)
        try JSONSerialization.data(withJSONObject: data).write(to: path)
    }
}
let text = try run([], tty: true)
precondition(text.contains("ACTIVE") && text.contains("ahead of pace") && !text.contains("^D"))
let lines = ("\u{1b}[1;38;2;122;162;247m❯\u{1b}[0m agyq\n" + text).split(separator: "\n", omittingEmptySubsequences: false)
let cell: CGFloat = 18, leading: CGFloat = 44, inset: CGFloat = 56
let ansi = try NSRegularExpression(pattern: "\u{1b}\\[([0-9;]+)m")
func plain(_ line: Substring) -> String {
    ansi.stringByReplacingMatches(in: String(line), range: NSRange(location: 0, length: line.utf16.count), withTemplate: "")
}
let width = inset * 2 + cell * CGFloat(lines.map { plain($0).count }.max()!)
let height = inset * 2 + leading * CGFloat(lines.count - 1)
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(width), pixelsHigh: Int(height),
                              bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                              colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
func rgb(_ r: Int, _ g: Int, _ b: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(r)/255, green: CGFloat(g)/255, blue: CGFloat(b)/255, alpha: 1)
}
let background = rgb(13, 17, 23), white = rgb(230, 237, 243)
background.setFill()
NSRect(x: 0, y: 0, width: width, height: height).fill()
for (row, line) in lines.enumerated() {
    let string = String(line) as NSString
    var x = inset, start = 0, bold = false
    var color = white, fill: NSColor?
    let y = height - inset - CGFloat(row + 1) * leading
    func draw(to end: Int) {
        let chunk = string.substring(with: NSRange(location: start, length: end - start))
        let font = NSFont(name: bold ? "Menlo-Bold" : "Menlo", size: 30)!
        for glyph in chunk {
            fill?.setFill()
            if fill != nil { NSRect(x: x, y: y, width: cell, height: leading).fill() }
            (String(glyph) as NSString).draw(at: NSPoint(x: x, y: y + 4),
                                            withAttributes: [.font: font, .foregroundColor: color])
            x += cell
        }
    }
    for match in ansi.matches(in: string as String, range: NSRange(location: 0, length: string.length)) {
        draw(to: match.range.location)
        let codes = string.substring(with: match.range(at: 1)).split(separator: ";").compactMap { Int($0) }
        bold = codes.first == 1
        color = codes.contains(30) ? background : white
        fill = nil
        if codes.count >= 5 {
            let values = Array(codes.suffix(5))
            let tint = rgb(values[2], values[3], values[4])
            if values[0] == 48 { fill = tint } else { color = tint }
        }
        start = NSMaxRange(match.range)
    }
    draw(to: string.length)
}
try bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "docs/demo/agyq.png"))
