import GRPCCore

/// Shared with the future iOS client. The caller supplies a trusted transport to
/// a Music Assistant capable daemon. No AppKit, local subprocess or Unix socket.
public enum MusicAssistant {
    public static let serviceID = "music-assistant"

    public enum Failure: Error {
        case unavailable
        case invalidCredentials
        case invalidDestination
    }

    public enum Collection: String, CaseIterable, Sendable {
        case tracks, albums, artists, playlists, radios
    }

    public enum Transport: String, Sendable {
        case play, pause, next, previous, stop
    }

    public enum Action: Sendable {
        case queues
        case queue(String)
        case browse(Collection, offset: UInt32)
        case search(String)
        case play(queue: String, uri: String)
        case append(queue: String, uri: String)
        case control(Transport, queue: String)
        case favorite(uri: String)
        case unfavorite(type: String, libraryID: UInt32)
        case playlistAdd(id: UInt32, uri: String)
        case changes(revision: String)

        public var request: Kopuz_V1_AssistantRequest {
            let words: [String]
            switch self {
            case .queues: words = ["queues"]
            case let .queue(id): words = ["queue", id]
            case let .browse(kind, offset): words = ["library", kind.rawValue, String(offset)]
            case let .search(query): words = ["search", query]
            case let .play(queue, uri): words = ["play", queue, uri]
            case let .append(queue, uri): words = ["append", queue, uri]
            case let .control(command, queue): words = [command.rawValue, queue]
            case let .favorite(uri): words = ["favorite", uri]
            case let .unfavorite(type, id): words = ["unfavorite", type, String(id)]
            case let .playlistAdd(id, uri): words = ["playlist-add", String(id), uri]
            case let .changes(revision): words = ["changes", revision]
            }
            return .with { $0.words = words }
        }
    }

    public static func draft(endpoint: String, token: String) -> Kopuz_V1_SourceDraft {
        .with {
            $0.service = serviceID
            $0.name = "Music Assistant"
            $0.values = [.with { $0.key = "url"; $0.value = endpoint }]
            $0.secrets = [.with { $0.key = "token"; $0.value = token }]
        }
    }
}

extension Kopuz_V1_Kopuz.Client {
    /// Use the same picker descriptor as Android and Linux. A missing descriptor
    /// means this daemon does not support Music Assistant.
    public func assistantService() async throws -> Kopuz_V1_ServiceInfo? {
        let list = try await getServices(.init())
        return list.services.first { $0.id == MusicAssistant.serviceID }
    }

    /// The catalog owns its queues. Do not select it as a local scan source.
    public func connectAssistant(endpoint: String, token: String) async throws -> Kopuz_V1_SourceInfo {
        guard try await assistantService() != nil else { throw MusicAssistant.Failure.unavailable }
        let draft = MusicAssistant.draft(endpoint: endpoint, token: token)
        let check = try await checkSourceDraft(draft)
        guard check.problems.isEmpty else { throw MusicAssistant.Failure.invalidCredentials }
        return try await upsertSource(draft)
    }

    public func assistantRows(_ action: MusicAssistant.Action) async throws -> [Kopuz_V1_AssistantRow] {
        let response = try await musicAssistant(action.request)
        return response.rows
    }

    public func assistantTransfers() async throws -> [Kopuz_V1_ExternalDevice] {
        let result = try await getExternalDevices(.with { $0.sourceID = MusicAssistant.serviceID })
        return result.devices.filter { $0.id.hasPrefix("ma:[") }
    }

    public func transferAssistant(to device: Kopuz_V1_ExternalDevice) async throws {
        guard device.id.hasPrefix("ma:[") else { throw MusicAssistant.Failure.invalidDestination }
        _ = try await selectExternalDevice(.with {
            $0.sourceID = MusicAssistant.serviceID
            $0.deviceID = device.id
        })
    }
}
