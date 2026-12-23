import XCTest

/// Recorre la app en el simulador con audio local y saca capturas.
final class UITests: XCTestCase {
    private func shot(_ name: String) {
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot(), quality: .medium)
        a.name = name
        a.lifetime = .keepAlways
        add(a)
        if let dir = ProcessInfo.processInfo.environment["SHOTS"] {
            try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: "\(dir)/\(name).png"))
        }
    }

    func testMainFlow() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchEnvironment["RUSTIFY_DEMO"] = try XCTUnwrap(ProcessInfo.processInfo.environment["DEMO_AUDIO"])
        app.launch()
        shot("1-buscar")
        app.tabBars.buttons["Biblioteca"].tap()
        XCTAssertTrue(app.staticTexts["Para el coche"].waitForExistence(timeout: 5))
        shot("2-biblioteca")
        app.staticTexts["Para el coche"].tap()
        XCTAssertTrue(app.buttons["Reproducir"].firstMatch.waitForExistence(timeout: 5))
        app.buttons["Reproducir"].firstMatch.tap()
        let mini = app.buttons["mini"]
        XCTAssertTrue(mini.waitForExistence(timeout: 10))
        shot("3-playlist")
        mini.tap()
        let title = app.staticTexts["title"]
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        XCTAssertEqual(title.label, "Canción de prueba 1")

        // El tiempo avanza de verdad.
        sleep(3)
        XCTAssertNotEqual(app.staticTexts["time"].label, "0:00")
        shot("4-reproductor")

        // Segundo plano: 15 s fuera de la app y la música tiene que haber seguido.
        let before = secs(app.staticTexts["time"].label)
        XCUIDevice.shared.press(.home)
        sleep(15)
        app.activate()
        XCTAssertTrue(title.waitForExistence(timeout: 5))
        let after = secs(app.staticTexts["time"].label)
        XCTAssertGreaterThan(after - before, 12, "se paró en segundo plano: \(before) -> \(after)")

        app.buttons["next"].tap()
        expectation(for: NSPredicate(format: "label == %@", "Canción de prueba 2"), evaluatedWith: title)
        waitForExpectations(timeout: 8)
        app.buttons["Cola"].tap()
        sleep(1)
        shot("5-cola")
    }

    private func secs(_ s: String) -> Int { s.split(separator: ":").reduce(0) { $0 * 60 + (Int($1) ?? 0) } }
}
