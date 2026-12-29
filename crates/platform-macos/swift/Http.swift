import Foundation

typealias HttpChunkSink = @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Bool

private func writeCString(_ value: String, _ target: UnsafeMutablePointer<CChar>?, _ capacity: Int) {
    guard let target, capacity > 0 else { return }
    _ = value.withCString { strlcpy(target, $0, capacity) }
}

// One bounded HTTP exchange. Redirects are never followed by URLSession: the
// caller validates each Location against its own allowlist before asking for
// the next request. Delegate callbacks run on a private serial queue while the
// calling thread waits on the semaphore.
final class HttpOnceDelegate: NSObject, URLSessionDataDelegate {
    let semaphore = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private let maxBytes: Int
    private let sink: HttpChunkSink?
    private let context: UnsafeMutableRawPointer?
    private var active = true
    private var delivered = 0
    private var status: UInt16 = 0
    private var location: String?
    private var errorMessage: String?

    init(maxBytes: Int, sink: HttpChunkSink?, context: UnsafeMutableRawPointer?) {
        self.maxBytes = maxBytes
        self.sink = sink
        self.context = context
    }

    func deactivate() {
        lock.lock()
        active = false
        lock.unlock()
    }

    func snapshot() -> (UInt16, String?, String?) {
        lock.lock()
        defer { lock.unlock() }
        return (status, location, errorMessage)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        lock.lock()
        status = UInt16(clamping: response.statusCode)
        if let value = response.value(forHTTPHeaderField: "Location") {
            location = value
        }
        lock.unlock()
        completionHandler(nil)
    }

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        didReceive response: URLResponse,
        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
    ) {
        lock.lock()
        if let http = response as? HTTPURLResponse {
            status = UInt16(clamping: http.statusCode)
            if let value = http.value(forHTTPHeaderField: "Location") {
                location = value
            }
        } else {
            errorMessage = "无效的 HTTP 响应"
        }
        lock.unlock()
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        // Hold the lock while invoking the Rust sink so `deactivate()` from the
        // calling thread cannot return while the sink pointer is still in use.
        lock.lock()
        defer { lock.unlock() }
        guard active, errorMessage == nil else { return }
        let remaining = maxBytes - delivered
        guard remaining > 0, !data.isEmpty else {
            if remaining <= 0 { dataTask.cancel() }
            return
        }
        let chunk = data.prefix(remaining)
        let truncated = data.count > remaining
        delivered += chunk.count
        if let sink {
            let keepGoing = chunk.withUnsafeBytes { raw -> Bool in
                guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return true }
                return sink(context, base, chunk.count)
            }
            if !keepGoing {
                dataTask.cancel()
                return
            }
        }
        if truncated {
            dataTask.cancel()
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        lock.lock()
        if errorMessage == nil, let error {
            let ns = error as NSError
            if ns.domain == NSURLErrorDomain && ns.code == NSURLErrorCancelled && status != 0 {
                // Cancelled only because the byte cap was reached.
            } else {
                errorMessage = error.localizedDescription
                status = 0
            }
        }
        lock.unlock()
        semaphore.signal()
    }
}

@_cdecl("pipit_http_request_once")
func httpRequestOnce(
    _ methodPtr: UnsafePointer<CChar>,
    _ urlPtr: UnsafePointer<CChar>,
    _ bodyPtr: UnsafePointer<UInt8>?,
    _ bodyLen: Int,
    _ contentTypePtr: UnsafePointer<CChar>?,
    _ timeoutMs: UInt32,
    _ maxBytes: Int,
    _ outStatus: UnsafeMutablePointer<UInt16>?,
    _ outLocation: UnsafeMutablePointer<CChar>?,
    _ locationCapacity: Int,
    _ sink: HttpChunkSink?,
    _ context: UnsafeMutableRawPointer?,
    _ outError: UnsafeMutablePointer<CChar>?,
    _ errorCapacity: Int
) -> Bool {
    return autoreleasepool {
        let method = String(cString: methodPtr)
        let urlString = String(cString: urlPtr)
        guard maxBytes >= 0, bodyLen >= 0, let url = URL(string: urlString),
              let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http",
              let host = url.host, !host.isEmpty
        else {
            writeCString("无效的 HTTP 地址", outError, errorCapacity)
            return false
        }
        let timeout = max(0.5, min(Double(timeoutMs) / 1000.0, 15.0))
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = timeout
        configuration.timeoutIntervalForResource = timeout
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.httpCookieStorage = nil
        configuration.urlCredentialStorage = nil
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData,
                                 timeoutInterval: timeout)
        request.httpMethod = method
        if let contentTypePtr {
            request.setValue(String(cString: contentTypePtr), forHTTPHeaderField: "Content-Type")
        }
        if let bodyPtr, bodyLen > 0 {
            request.httpBody = Data(bytes: bodyPtr, count: bodyLen)
        }
        let delegate = HttpOnceDelegate(maxBytes: maxBytes, sink: sink, context: context)
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        let session = URLSession(configuration: configuration, delegate: delegate, delegateQueue: queue)
        let task = session.dataTask(with: request)
        task.resume()
        let waited = delegate.semaphore.wait(timeout: .now() + timeout + 1.0)
        if waited == .timedOut {
            task.cancel()
            _ = delegate.semaphore.wait(timeout: .now() + 1.0)
            delegate.deactivate()
            session.invalidateAndCancel()
            writeCString("HTTP 请求超时", outError, errorCapacity)
            return false
        }
        delegate.deactivate()
        session.finishTasksAndInvalidate()
        let (status, location, error) = delegate.snapshot()
        if let error {
            writeCString(error, outError, errorCapacity)
            return false
        }
        guard status != 0 else {
            writeCString("未收到有效的 HTTP 响应", outError, errorCapacity)
            return false
        }
        let locationValue = location ?? ""
        if locationValue.utf8.count >= max(1, locationCapacity) {
            writeCString("HTTP 重定向地址过长", outError, errorCapacity)
            return false
        }
        outStatus?.pointee = status
        writeCString(locationValue, outLocation, locationCapacity)
        return true
    }
}
