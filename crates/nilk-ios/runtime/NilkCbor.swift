import Foundation

/// The CBOR subset plugin values use, to and from plain Swift values: nil,
/// Bool, Int64 (any integer), Double (any float), String, Data, [Any?] and
/// [String: Any?]. Encoding also takes the other integer and float types.
enum NilkCbor {
    struct Unsupported: Error, CustomStringConvertible {
        let description: String
    }

    static func encode(_ value: Any?) throws -> Data {
        var out = Data()
        try write(&out, value)
        return out
    }

    static func decode(_ data: Data) throws -> Any? {
        if data.isEmpty { return nil }
        var reader = Reader(bytes: [UInt8](data))
        return try reader.value()
    }

    private static func head(_ out: inout Data, _ major: UInt8, _ n: UInt64) {
        let m = major << 5
        switch n {
        case 0...23: out.append(m | UInt8(n))
        case 24...0xff: out.append(m | 24); out.append(UInt8(n))
        case 0x100...0xffff: out.append(m | 25); be(&out, n, 2)
        case 0x10000...0xffff_ffff: out.append(m | 26); be(&out, n, 4)
        default: out.append(m | 27); be(&out, n, 8)
        }
    }

    private static func be(_ out: inout Data, _ n: UInt64, _ count: Int) {
        for i in stride(from: count - 1, through: 0, by: -1) {
            out.append(UInt8((n >> (8 * UInt64(i))) & 0xff))
        }
    }

    private static func int(_ out: inout Data, _ v: Int64) {
        if v >= 0 { head(&out, 0, UInt64(v)) } else { head(&out, 1, UInt64(-1 - v)) }
    }

    private static func write(_ out: inout Data, _ value: Any?) throws {
        guard let value = value else { out.append(0xf6); return }
        switch value {
        case is NSNull: out.append(0xf6)
        case let v as Bool: out.append(v ? 0xf5 : 0xf4)
        case let v as Int: int(&out, Int64(v))
        case let v as Int64: int(&out, v)
        case let v as Int32: int(&out, Int64(v))
        case let v as Int16: int(&out, Int64(v))
        case let v as Int8: int(&out, Int64(v))
        case let v as UInt: head(&out, 0, UInt64(v))
        case let v as UInt64: head(&out, 0, v)
        case let v as UInt32: head(&out, 0, UInt64(v))
        case let v as UInt16: head(&out, 0, UInt64(v))
        case let v as UInt8: head(&out, 0, UInt64(v))
        case let v as Double: out.append(0xfb); be(&out, v.bitPattern, 8)
        case let v as Float: out.append(0xfb); be(&out, Double(v).bitPattern, 8)
        case let v as String:
            let bytes = Data(v.utf8)
            head(&out, 3, UInt64(bytes.count)); out.append(bytes)
        case let v as Data: head(&out, 2, UInt64(v.count)); out.append(v)
        case let v as [String: Any?]:
            head(&out, 5, UInt64(v.count))
            for (k, x) in v { try write(&out, k); try write(&out, x) }
        case let v as [AnyHashable: Any]:
            head(&out, 5, UInt64(v.count))
            for (k, x) in v { try write(&out, k.base); try write(&out, x) }
        case let v as [Any?]:
            head(&out, 4, UInt64(v.count))
            for x in v { try write(&out, x) }
        default:
            throw Unsupported(description: "NilkCbor can't encode \(type(of: value)): use dictionaries, arrays, strings, numbers, booleans, Data or nil")
        }
    }

    private struct Reader {
        let bytes: [UInt8]
        var i = 0

        mutating func byte() throws -> UInt8 {
            guard i < bytes.count else { throw Unsupported(description: "CBOR: truncated") }
            defer { i += 1 }
            return bytes[i]
        }

        mutating func be(_ n: Int) throws -> UInt64 {
            var x: UInt64 = 0
            for _ in 0..<n {
                let b = try byte()
                x = (x << 8) | UInt64(b)
            }
            return x
        }

        mutating func uint(_ info: UInt8) throws -> UInt64 {
            switch info {
            case 0...23: return UInt64(info)
            case 24: return try be(1)
            case 25: return try be(2)
            case 26: return try be(4)
            case 27: return try be(8)
            default: throw Unsupported(description: "CBOR: indefinite or reserved length")
            }
        }

        mutating func take(_ n: Int) throws -> [UInt8] {
            guard i + n <= bytes.count else { throw Unsupported(description: "CBOR: truncated") }
            defer { i += n }
            return Array(bytes[i..<(i + n)])
        }

        mutating func value() throws -> Any? {
            let first = try byte()
            let major = first >> 5
            let info = first & 0x1f
            // Indefinite length (serde's maps and sequences of unknown
            // size): items until a 0xff "break".
            if info == 31 && (2...5).contains(major) { return try indefinite(major) }
            switch major {
            case 0: return try Int64(bitPattern: uint(info))
            case 1:
                let n = try uint(info)
                return -1 - Int64(bitPattern: n)
            case 2:
                let n = try uint(info)
                return try Data(take(Int(n)))
            case 3:
                let n = try uint(info)
                return try String(decoding: take(Int(n)), as: UTF8.self)
            case 4:
                let n = try Int(uint(info))
                var list: [Any?] = []
                list.reserveCapacity(n)
                for _ in 0..<n { list.append(try value()) }
                return list
            case 5:
                let n = try Int(uint(info))
                var map: [String: Any?] = [:]
                for _ in 0..<n {
                    let k = try value()
                    let key = (k as? String) ?? String(describing: k ?? "null")
                    map[key] = try value()
                }
                return map
            case 6:
                _ = try uint(info)
                return try value()
            default:
                switch info {
                case 20: return false
                case 21: return true
                case 22, 23: return nil
                case 25: return try NilkCbor.half(be(2))
                case 26: return try Double(Float(bitPattern: UInt32(be(4))))
                case 27: return try Double(bitPattern: be(8))
                default: throw Unsupported(description: "CBOR: unsupported simple value \(info)")
                }
            }
        }

        private mutating func atBreak() throws -> Bool {
            guard i < bytes.count else { throw Unsupported(description: "CBOR: truncated") }
            if bytes[i] == 0xff { i += 1; return true }
            return false
        }

        private mutating func indefinite(_ major: UInt8) throws -> Any? {
            switch major {
            case 2:
                var data = Data()
                while try !atBreak() {
                    guard let chunk = try value() as? Data else {
                        throw Unsupported(description: "CBOR: bad byte string chunk")
                    }
                    data.append(chunk)
                }
                return data
            case 3:
                var text = ""
                while try !atBreak() {
                    guard let chunk = try value() as? String else {
                        throw Unsupported(description: "CBOR: bad text chunk")
                    }
                    text += chunk
                }
                return text
            case 4:
                var list: [Any?] = []
                while try !atBreak() { list.append(try value()) }
                return list
            default:
                var map: [String: Any?] = [:]
                while try !atBreak() {
                    let k = try value()
                    let key = (k as? String) ?? String(describing: k ?? "null")
                    map[key] = try value()
                }
                return map
            }
        }
    }

    /// An IEEE half float's value (Float16 is unavailable on some targets).
    fileprivate static func half(_ h: UInt64) -> Double {
        let exp = Int((h >> 10) & 0x1f)
        let mant = Double(h & 0x3ff)
        let v: Double
        switch exp {
        case 0: v = mant * pow(2, -24)
        case 31: v = mant == 0 ? .infinity : .nan
        default: v = (mant + 1024) * pow(2, Double(exp - 25))
        }
        return (h & 0x8000) != 0 ? -v : v
    }
}
