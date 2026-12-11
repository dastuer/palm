import Darwin
import Foundation

/// Minimal zero-dependency HTTP/1.1 + SSE client over a local Unix Domain Socket (`palm.sock`).
final class UdsClient: Sendable {
    enum ClientError: Error, LocalizedError {
        case socketFailed(Int32)
        case connectFailed(Int32)
        case writeFailed
        case invalidResponse
        case httpError(Int, String)

        var errorDescription: String? {
            switch self {
            case .socketFailed(let c): return "创建本地连接失败 (errno \(c))"
            case .connectFailed(let c): return "无法连接后台服务 (errno \(c))"
            case .writeFailed: return "发送本地请求失败"
            case .invalidResponse: return "后台响应格式无效"
            case .httpError(let code, let body): return "HTTP \(code): \(body)"
            }
        }
    }

    let socketPath: String

    init(socketPath: String) {
        self.socketPath = socketPath
    }

    private func connectSocket(timeoutSec: Int = 5) throws -> Int32 {
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw ClientError.socketFailed(errno) }

        var nosig: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &nosig, socklen_t(MemoryLayout<Int32>.size))

        if timeoutSec > 0 {
            var tv = timeval(tv_sec: timeoutSec, tv_usec: 0)
            setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
            setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = Array(socketPath.utf8)
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path) - 1
        guard pathBytes.count <= maxLen else {
            Darwin.close(fd)
            throw ClientError.connectFailed(ENAMETOOLONG)
        }
        withUnsafeMutablePointer(to: &addr.sun_path) { ptr in
            ptr.withMemoryRebound(to: UInt8.self, capacity: maxLen + 1) { dst in
                for (i, b) in pathBytes.enumerated() {
                    dst[i] = b
                }
                dst[pathBytes.count] = 0
            }
        }

        let res = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                Darwin.connect(fd, sa, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard res == 0 else {
            let err = errno
            Darwin.close(fd)
            throw ClientError.connectFailed(err)
        }
        return fd
    }

    private func writeAll(fd: Int32, data: Data) throws {
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var sent = 0
            while sent < data.count {
                let n = Darwin.write(fd, base.advanced(by: sent), data.count - sent)
                if n <= 0 {
                    if errno == EINTR { continue }
                    throw ClientError.writeFailed
                }
                sent += n
            }
        }
    }

    func request(method: String, path: String, jsonBody: [String: Any]? = nil) throws -> Data {
        let fd = try connectSocket(timeoutSec: 5)
        defer { Darwin.close(fd) }

        let bodyData: Data
        if let jsonBody {
            bodyData = try JSONSerialization.data(withJSONObject: jsonBody)
        } else {
            bodyData = Data()
        }

        var head = "\(method) \(path) HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n"
        if !bodyData.isEmpty {
            head += "Content-Type: application/json\r\nContent-Length: \(bodyData.count)\r\n"
        }
        head += "\r\n"

        var payload = Data(head.utf8)
        payload.append(bodyData)
        try writeAll(fd: fd, data: payload)

        var raw = Data()
        var buf = [UInt8](repeating: 0, count: 8192)
        while true {
            let n = Darwin.read(fd, &buf, buf.count)
            if n > 0 {
                raw.append(buf, count: n)
            } else if n == 0 {
                break
            } else if errno == EINTR {
                continue
            } else {
                break
            }
        }

        let sep = Data("\r\n\r\n".utf8)
        guard let range = raw.range(of: sep) else { throw ClientError.invalidResponse }
        let headerText = String(data: raw[..<range.lowerBound], encoding: .utf8) ?? ""
        let rawBody = Data(raw[range.upperBound...])

        let lines = headerText.split(separator: "\r\n")
        guard let statusLine = lines.first else { throw ClientError.invalidResponse }
        let parts = statusLine.split(separator: " ")
        let statusCode = parts.count >= 2 ? (Int(parts[1]) ?? 0) : 0

        let isChunked = lines.contains {
            $0.lowercased().hasPrefix("transfer-encoding:") && $0.lowercased().contains("chunked")
        }
        let body = isChunked ? decodeChunked(rawBody) : rawBody

        guard (200..<300).contains(statusCode) else {
            throw ClientError.httpError(statusCode, String(data: body, encoding: .utf8) ?? "")
        }
        return body
    }

    /// Streams SSE snapshots from `GET /admin/events`. Blocks the calling background thread until cancelled or disconnected.
    func streamStatusEvents(
        isCancelled: @escaping () -> Bool,
        onSnapshot: @escaping (AdminSnapshot) -> Void
    ) throws {
        let fd = try connectSocket(timeoutSec: 25)
        defer { Darwin.close(fd) }

        let req = "GET /admin/events HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\nConnection: keep-alive\r\n\r\n"
        try writeAll(fd: fd, data: Data(req.utf8))

        var buffer = Data()
        var headersParsed = false
        var isChunked = false
        var decodedStream = Data()
        var chunkParseState = ChunkedStreamDecoder()
        let decoder = JSONDecoder()

        var buf = [UInt8](repeating: 0, count: 4096)
        let headerSep = Data("\r\n\r\n".utf8)

        while !isCancelled() {
            let n = Darwin.read(fd, &buf, buf.count)
            if n > 0 {
                buffer.append(buf, count: n)
            } else if n == 0 {
                break
            } else {
                if errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK {
                    continue
                }
                break
            }

            if !headersParsed {
                guard let range = buffer.range(of: headerSep) else { continue }
                let headerText = String(data: buffer[..<range.lowerBound], encoding: .utf8) ?? ""
                isChunked = headerText.lowercased().contains("transfer-encoding: chunked")
                buffer = Data(buffer[range.upperBound...])
                headersParsed = true
            }

            if isChunked {
                decodedStream.append(chunkParseState.feed(&buffer))
            } else {
                decodedStream.append(buffer)
                buffer.removeAll(keepingCapacity: true)
            }

            // Parse complete SSE events delimited by "\n\n"
            let eventSep = Data("\n\n".utf8)
            while let evRange = decodedStream.range(of: eventSep) {
                let block = decodedStream[..<evRange.lowerBound]
                decodedStream.removeSubrange(..<evRange.upperBound)
                if let text = String(data: block, encoding: .utf8) {
                    var dataLines: [String] = []
                    for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
                        let clean = line.trimmingCharacters(in: CharacterSet(charactersIn: "\r"))
                        if clean.hasPrefix("data:") {
                            let val = clean.dropFirst(5).trimmingCharacters(in: .whitespaces)
                            dataLines.append(val)
                        }
                    }
                    let joined = dataLines.joined(separator: "\n")
                    if !joined.isEmpty, let payload = joined.data(using: .utf8),
                       let snap = try? decoder.decode(AdminSnapshot.self, from: payload) {
                        onSnapshot(snap)
                    }
                }
            }
        }
    }

    private func decodeChunked(_ data: Data) -> Data {
        var copy = data
        var d = ChunkedStreamDecoder()
        return d.feed(&copy)
    }
}

private struct ChunkedStreamDecoder {
    private var remaining: Int? = nil

    mutating func feed(_ input: inout Data) -> Data {
        var out = Data()
        let crlf = Data("\r\n".utf8)
        while !input.isEmpty {
            if let rem = remaining {
                if rem == 0 {
                    // Consume trailing CRLF after chunk payload
                    if input.count < 2 { break }
                    input.removeFirst(2)
                    remaining = nil
                    continue
                }
                let take = min(rem, input.count)
                out.append(input.prefix(take))
                input.removeFirst(take)
                remaining = rem - take
            } else {
                guard let lineEnd = input.range(of: crlf) else { break }
                let sizeStr = String(data: input[..<lineEnd.lowerBound], encoding: .utf8)?
                    .split(separator: ";").first?
                    .trimmingCharacters(in: .whitespaces) ?? ""
                input.removeSubrange(..<lineEnd.upperBound)
                guard let size = Int(sizeStr, radix: 16) else { break }
                if size == 0 {
                    input.removeAll()
                    break
                }
                remaining = size
            }
        }
        return out
    }
}
