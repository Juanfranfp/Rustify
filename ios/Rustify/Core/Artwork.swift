import SwiftUI
import UIKit

/// Portadas: miniatura de YouTube recortada a cuadrado, con caché en memoria limitada.
@MainActor
enum Artwork {
    private static let cache: NSCache<NSString, UIImage> = {
        let c = NSCache<NSString, UIImage>()
        c.countLimit = 150
        return c
    }()

    static func cached(_ id: String) -> UIImage? { cache.object(forKey: id as NSString) }

    static func load(_ id: String) async -> UIImage? {
        if let i = cached(id) { return i }
        guard let url = URL(string: "https://i.ytimg.com/vi/\(id)/hqdefault.jpg"),
              let (d, r) = try? await URLSession.shared.data(from: url), (r as? HTTPURLResponse)?.statusCode == 200,
              let img = await Task.detached(operation: { crop(d) }).value else { return nil }
        cache.setObject(img, forKey: id as NSString)
        return img
    }

    /// hqdefault es 480x360 con bandas negras arriba y abajo: se queda el cuadrado central de 270.
    nonisolated private static func crop(_ d: Data) -> UIImage? {
        guard let cg = UIImage(data: d)?.cgImage else { return nil }
        let side = CGFloat(cg.height) * 0.75
        let r = CGRect(x: (CGFloat(cg.width) - side) / 2, y: (CGFloat(cg.height) - side) / 2, width: side, height: side)
        return cg.cropping(to: r).map { UIImage(cgImage: $0) }
    }
}

struct Cover: View {
    let id: String
    var radius: CGFloat = 8
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            Rectangle().fill(.white.opacity(0.08))
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                Image(systemName: "music.note").foregroundStyle(.secondary)
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
        .accessibilityHidden(true)
        .task(id: id) {
            image = Artwork.cached(id)
            if image == nil { image = await Artwork.load(id) }
        }
    }
}
