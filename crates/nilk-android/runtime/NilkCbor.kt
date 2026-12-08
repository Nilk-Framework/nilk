package dev.nilk

import java.io.ByteArrayOutputStream

/**
 * The CBOR subset plugin values use, to and from plain Kotlin values:
 * null, Boolean, Long (any integer), Double (any float), String,
 * ByteArray, List<Any?> and Map<Any?, Any?> (keys are usually Strings).
 * Encoding also takes Int, Short, Byte, Float, arrays and Unit (as null).
 */
object NilkCbor {
    fun encode(value: Any?): ByteArray {
        val out = ByteArrayOutputStream()
        write(out, value)
        return out.toByteArray()
    }

    fun decode(bytes: ByteArray): Any? {
        if (bytes.isEmpty()) return null
        val r = Reader(bytes)
        return r.value()
    }

    private fun head(out: ByteArrayOutputStream, major: Int, n: Long) {
        val m = major shl 5
        when {
            n in 0..23 -> out.write(m or n.toInt())
            n in 24..0xff -> { out.write(m or 24); out.write(n.toInt()) }
            n in 0x100..0xffff -> { out.write(m or 25); be(out, n, 2) }
            n in 0x10000..0xffffffffL -> { out.write(m or 26); be(out, n, 4) }
            else -> { out.write(m or 27); be(out, n, 8) }
        }
    }

    private fun be(out: ByteArrayOutputStream, n: Long, bytes: Int) {
        for (i in bytes - 1 downTo 0) out.write(((n ushr (8 * i)) and 0xff).toInt())
    }

    private fun write(out: ByteArrayOutputStream, v: Any?) {
        when (v) {
            null, is Unit -> out.write(0xf6)
            is Boolean -> out.write(if (v) 0xf5 else 0xf4)
            is Long -> if (v >= 0) head(out, 0, v) else head(out, 1, -1 - v)
            is Int, is Short, is Byte -> write(out, (v as Number).toLong())
            is Double -> { out.write(0xfb); be(out, java.lang.Double.doubleToRawLongBits(v), 8) }
            is Float -> write(out, v.toDouble())
            is String -> {
                val b = v.toByteArray(Charsets.UTF_8)
                head(out, 3, b.size.toLong()); out.write(b)
            }
            is ByteArray -> { head(out, 2, v.size.toLong()); out.write(v) }
            is Map<*, *> -> {
                head(out, 5, v.size.toLong())
                for ((k, x) in v) { write(out, k); write(out, x) }
            }
            is Collection<*> -> { head(out, 4, v.size.toLong()); for (x in v) write(out, x) }
            is Array<*> -> write(out, v.asList())
            is IntArray -> write(out, v.asList())
            is LongArray -> write(out, v.asList())
            is DoubleArray -> write(out, v.asList())
            is Enum<*> -> write(out, v.name)
            else -> throw IllegalArgumentException(
                "NilkCbor can't encode ${v::class.java.name}: use maps, lists, strings, numbers, booleans, byte arrays or null")
        }
    }

    private class Reader(val b: ByteArray) {
        var i = 0

        fun byte(): Int = b[i++].toInt() and 0xff

        fun uint(info: Int): Long = when (info) {
            in 0..23 -> info.toLong()
            24 -> byte().toLong()
            25 -> be(2)
            26 -> be(4)
            27 -> be(8)
            else -> throw IllegalArgumentException("CBOR: indefinite or reserved length")
        }

        fun be(n: Int): Long {
            var x = 0L
            repeat(n) { x = (x shl 8) or byte().toLong() }
            return x
        }

        fun value(): Any? {
            val first = byte()
            val major = first ushr 5
            val info = first and 0x1f
            // Indefinite length (serde's maps and sequences of unknown size):
            // items until a 0xff "break".
            if (info == 31 && major in 2..5) return indefinite(major)
            return when (major) {
                0 -> uint(info)
                1 -> -1 - uint(info)
                2 -> { val n = uint(info).toInt(); b.copyOfRange(i, i + n).also { i += n } }
                3 -> { val n = uint(info).toInt(); String(b, i, n, Charsets.UTF_8).also { i += n } }
                4 -> List(uint(info).toInt()) { value() }
                5 -> {
                    val n = uint(info).toInt()
                    val m = LinkedHashMap<Any?, Any?>(n)
                    repeat(n) { val k = value(); m[k] = value() }
                    m
                }
                6 -> { uint(info); value() } // a tag: its value
                else -> when (info) {
                    20 -> false
                    21 -> true
                    22, 23 -> null
                    25 -> half(be(2).toInt())
                    26 -> java.lang.Float.intBitsToFloat(be(4).toInt()).toDouble()
                    27 -> java.lang.Double.longBitsToDouble(be(8))
                    else -> throw IllegalArgumentException("CBOR: unsupported simple value $info")
                }
            }
        }

        private fun atBreak(): Boolean = ((b[i].toInt() and 0xff) == 0xff).also { if (it) i++ }

        private fun indefinite(major: Int): Any? = when (major) {
            2 -> java.io.ByteArrayOutputStream().apply {
                while (!atBreak()) write(value() as ByteArray)
            }.toByteArray()
            3 -> buildString { while (!atBreak()) append(value() as String) }
            4 -> ArrayList<Any?>().apply { while (!atBreak()) add(value()) }
            else -> LinkedHashMap<Any?, Any?>().apply {
                while (!atBreak()) { val k = value(); put(k, value()) }
            }
        }

        fun half(h: Int): Double {
            val exp = (h shr 10) and 0x1f
            val mant = h and 0x3ff
            val v = when (exp) {
                0 -> mant * Math.pow(2.0, -24.0)
                31 -> if (mant == 0) Double.POSITIVE_INFINITY else Double.NaN
                else -> (mant + 1024) * Math.pow(2.0, exp - 25.0)
            }
            return if (h and 0x8000 != 0) -v else v
        }
    }
}
