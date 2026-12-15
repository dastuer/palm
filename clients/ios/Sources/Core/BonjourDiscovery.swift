import Darwin
import Foundation
import Network

/// Native Bonjour (`_palm._tcp.`) discovery using `NWBrowser` + `NetService` address resolution.
@MainActor
public final class BonjourDiscovery: ObservableObject {
    @Published public private(set) var hosts: [DiscoveredHost] = []
    @Published public private(set) var scanning: Bool = false

    public var onHostResolved: ((DiscoveredHost) -> Void)?

    private var browser: NWBrowser?
    private let queue = DispatchQueue(label: "io.palm.client.bonjour")
    private var foundByService: [String: DiscoveredHost] = [:]
    private var activeResolvers: [String: ServiceResolver] = [:]

    public init() {}

    public func start() {
        guard browser == nil else { return }
        foundByService.removeAll()
        hosts = []

        let params = NWParameters()
        params.includePeerToPeer = true
        let descriptor = NWBrowser.Descriptor.bonjourWithTXTRecord(type: "_palm._tcp", domain: "local.")
        let nwBrowser = NWBrowser(for: descriptor, using: params)

        nwBrowser.stateUpdateHandler = { [weak self] newState in
            Task { @MainActor [weak self] in
                guard let self, self.browser === nwBrowser else { return }
                switch newState {
                case .ready:
                    self.scanning = true
                case .failed, .cancelled:
                    self.scanning = false
                default:
                    break
                }
            }
        }

        nwBrowser.browseResultsChangedHandler = { [weak self] results, changes in
            Task { @MainActor [weak self] in
                guard let self, self.browser === nwBrowser else { return }
                self.handleBrowseUpdate(results: results, changes: changes)
            }
        }

        browser = nwBrowser
        scanning = true
        nwBrowser.start(queue: queue)
    }

    public func stop() {
        browser?.cancel()
        browser = nil
        for resolver in activeResolvers.values {
            resolver.cancel()
        }
        activeResolvers.removeAll()
        scanning = false
    }

    private func handleBrowseUpdate(
        results: Set<NWBrowser.Result>,
        changes: Set<NWBrowser.Result.Change>
    ) {
        for change in changes {
            switch change {
            case .removed(let oldResult):
                if case .service(let name, _, _, _) = oldResult.endpoint {
                    activeResolvers[name]?.cancel()
                    activeResolvers.removeValue(forKey: name)
                    foundByService.removeValue(forKey: name)
                }
            case .added(let newResult):
                resolveResult(newResult)
            case .changed(old: _, new: let newResult, flags: _):
                resolveResult(newResult)
            case .identical:
                break
            @unknown default:
                break
            }
        }

        // Prune any entries no longer in the live result set.
        let activeNames = Set(results.compactMap { res -> String? in
            if case .service(let name, _, _, _) = res.endpoint { return name }
            return nil
        })
        for key in Array(foundByService.keys) where !activeNames.contains(key) {
            foundByService.removeValue(forKey: key)
        }
        publishHosts()
    }

    private func resolveResult(_ result: NWBrowser.Result) {
        guard case .service(let name, let type, let domain, _) = result.endpoint else { return }

        var txtDict: [String: String] = [:]
        if case .bonjour(let txtRecord) = result.metadata {
            txtDict = txtRecord.dictionary
        }

        // Pre-filter protocol version if TXT is already present on browse result.
        if let protoStr = txtDict["proto"], protoStr != String(ProtocolV2.version) {
            foundByService.removeValue(forKey: name)
            publishHosts()
            return
        }

        activeResolvers[name]?.cancel()
        let resolver = ServiceResolver(
            name: name,
            type: type,
            domain: domain,
            initialTxt: txtDict
        ) { [weak self] resolvedHost in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.activeResolvers.removeValue(forKey: name)
                guard let host = resolvedHost else { return }
                self.foundByService[name] = host
                self.publishHosts()
                self.onHostResolved?(host)
            }
        }
        activeResolvers[name] = resolver
        resolver.start()
    }

    private func publishHosts() {
        var seenIds = Set<String>()
        var unique: [DiscoveredHost] = []
        for host in foundByService.values {
            if seenIds.insert(host.serverId).inserted {
                unique.append(host)
            }
        }
        hosts = unique.sorted {
            $0.displayName.localizedCaseInsensitiveCompare($1.displayName) == .orderedAscending
        }
    }
}

// MARK: - NetService Resolver Helper

private final class ServiceResolver: NSObject, NetServiceDelegate {
    private let service: NetService
    private let initialTxt: [String: String]
    private var completion: ((DiscoveredHost?) -> Void)?

    init(
        name: String,
        type: String,
        domain: String,
        initialTxt: [String: String],
        completion: @escaping (DiscoveredHost?) -> Void
    ) {
        self.service = NetService(domain: domain, type: type, name: name)
        self.initialTxt = initialTxt
        self.completion = completion
        super.init()
        self.service.delegate = self
    }

    func start() {
        service.schedule(in: .main, forMode: .common)
        service.resolve(withTimeout: 5.0)
    }

    func cancel() {
        completion = nil
        service.delegate = nil
        service.stop()
    }

    func netServiceDidResolveAddress(_ sender: NetService) {
        defer { finish(nil) }
        guard sender.port > 0 else { return }
        guard let ip = Self.extractBestIP(from: sender.addresses) else { return }

        var txt = initialTxt
        if let txtData = sender.txtRecordData() {
            let parsed = NetService.dictionary(fromTXTRecord: txtData)
            for (k, v) in parsed {
                if let str = String(data: v, encoding: .utf8) {
                    txt[k] = str
                }
            }
        }

        guard let proto = txt["proto"], Int(proto) == Int(ProtocolV2.version) else {
            return
        }

        let serverId = txt["id"]?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
            ?? "\(ip):\(sender.port)"
        let displayName = txt["name"]?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
            ?? sender.name
        let os = txt["os"]?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
            ?? "macos"

        let host = DiscoveredHost(
            serviceName: sender.name,
            serverId: serverId,
            displayName: displayName,
            os: os,
            host: ip,
            port: sender.port
        )
        finish(host)
    }

    func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        finish(nil)
    }

    private func finish(_ host: DiscoveredHost?) {
        guard let cb = completion else { return }
        completion = nil
        service.delegate = nil
        service.stop()
        cb(host)
    }

    private static func extractBestIP(from addresses: [Data]?) -> String? {
        guard let addresses, !addresses.isEmpty else { return nil }
        var ipv6Fallback: String?

        for data in addresses {
            let result: (family: sa_family_t, ip: String)? = data.withUnsafeBytes { rawBuf in
                guard let baseAddr = rawBuf.baseAddress else { return nil }
                let sa = baseAddr.assumingMemoryBound(to: sockaddr.self)
                let family = sa.pointee.sa_family
                guard family == sa_family_t(AF_INET) || family == sa_family_t(AF_INET6) else {
                    return nil
                }
                var hostBuf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                let rc = getnameinfo(
                    sa,
                    socklen_t(data.count),
                    &hostBuf,
                    socklen_t(hostBuf.count),
                    nil,
                    0,
                    NI_NUMERICHOST
                )
                guard rc == 0 else { return nil }
                let ip = String(cString: hostBuf)
                return (family, ip)
            }

            guard let result else { continue }
            if result.family == sa_family_t(AF_INET) {
                return result.ip
            } else if ipv6Fallback == nil {
                // Strip link-local interface zone suffix if present only when not usable; keep non-link-local first.
                if !result.ip.hasPrefix("fe80:") {
                    ipv6Fallback = result.ip
                }
            }
        }
        return ipv6Fallback
    }
}

private extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}
