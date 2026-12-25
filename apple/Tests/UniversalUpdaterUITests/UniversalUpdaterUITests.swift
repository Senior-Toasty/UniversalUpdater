import XCTest
@testable import UniversalUpdater
@testable import UniversalUpdaterUI

final class UniversalUpdaterUITests: XCTestCase {

    func testAll14UpdateStatesHaveNonEmptyStatusLabels() {
        for state in UpdateState.allCases {
            let label = UpdatePresentationFormatters.statusLabel(for: state)
            XCTAssertFalse(label.isEmpty, "Missing label for \(state)")
        }
    }

    func testAllDownloadStatusesHaveLabels() {
        for status in DownloadStatus.allCases {
            let label = UpdatePresentationFormatters.downloadStatusLabel(for: status)
            XCTAssertFalse(label.isEmpty, "Missing label for \(status)")
        }
    }

    func testDisplayPercentageStaysBelow100UntilVerified() {
        let downloadingFull = DownloadProgress(
            downloadId: "d1",
            bytesDownloaded: 1024,
            totalBytes: 1024,
            percentage: 100.0,
            status: .downloading
        )
        let pct = UpdatePresentationFormatters.displayPercentage(for: downloadingFull)
        XCTAssertNotNil(pct)
        XCTAssertLessThan(pct ?? 100.0, 100.0)

        let verified = DownloadProgress(
            downloadId: "d1",
            bytesDownloaded: 1024,
            totalBytes: 1024,
            percentage: 100.0,
            status: .verified
        )
        XCTAssertEqual(UpdatePresentationFormatters.displayPercentage(for: verified), 100.0)

        let unknownTotal = DownloadProgress(
            downloadId: "d1",
            bytesDownloaded: 2048,
            totalBytes: nil,
            percentage: nil,
            status: .downloading
        )
        XCTAssertNil(UpdatePresentationFormatters.displayPercentage(for: unknownTotal))
    }

    func testETAFormatting() {
        XCTAssertEqual(UpdatePresentationFormatters.formatETA(45), "45s left")
        XCTAssertEqual(UpdatePresentationFormatters.formatETA(120), "2m left")
        XCTAssertEqual(UpdatePresentationFormatters.formatETA(3660), "1h 1m left")
    }
}
