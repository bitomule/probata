import SwiftUI

struct SummaryView: View {
    let lines: [Double]
    let shipping: Double

    var body: some View {
        VStack {
            ForEach(lines, id: \.self) { Text(String(format: "%.2f €", $0)) }
            Text(String(format: "Total %.2f €", lines.reduce(0, +) + shipping))
        }
    }
}
