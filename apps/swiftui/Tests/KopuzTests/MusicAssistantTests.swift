import KopuzProto
import Testing

@Test func assistantSecretsAreWriteOnly() {
    let draft = MusicAssistant.draft(endpoint: "wss://example.org/ws", token: "test-secret")
    #expect(draft.service == "music-assistant")
    #expect(draft.values.map(\.key) == ["url"])
    #expect(draft.secrets.map(\.key) == ["token"])
    #expect(draft.secrets.first?.value == "test-secret")
}

@Test func assistantCommandsPreserveArguments() {
    let query = MusicAssistant.Action.search("two words")
    #expect(query.request.words == ["search", "two words"])
    let page = MusicAssistant.Action.browse(.playlists, offset: 100)
    #expect(page.request.words == ["library", "playlists", "100"])
    let play = MusicAssistant.Action.play(queue: "room one", uri: "library://track/12")
    #expect(play.request.words == ["play", "room one", "library://track/12"])
}
