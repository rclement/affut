import SwiftUI

/// The camera's battery. It only reports a few coarse levels.
struct Battery: View {
    let level: String

    private var fill: CGFloat {
        switch level {
        case "full", "charging": return 1
        case "medium": return 0.6
        case "low": return 0.25
        default: return 0.08
        }
    }

    private var colour: Color {
        switch level {
        case "low", "empty": return .red
        case "charging": return .green
        default: return .white
        }
    }

    var body: some View {
        HStack(spacing: 4) {
            HStack(spacing: 1) {
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 3).stroke(Color.white.opacity(0.6), lineWidth: 1)
                    RoundedRectangle(cornerRadius: 1.5).fill(colour)
                        .frame(width: 20 * fill, height: 8)
                        .padding(.leading, 2)
                }
                .frame(width: 24, height: 12)
                Capsule().fill(Color.white.opacity(0.6)).frame(width: 2, height: 5)
            }
            if level == "charging" { Image(systemName: "bolt.fill").font(.caption2) }
            // Words only when it needs your attention.
            if level == "low" || level == "empty" {
                Text(level.capitalized).font(.footnote).foregroundColor(colour).fixedSize()
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Camera battery \(level)")
    }
}
