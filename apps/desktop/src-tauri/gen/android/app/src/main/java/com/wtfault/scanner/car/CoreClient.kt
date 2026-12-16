package com.wtfault.scanner.car

import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/**
 * The car screen's way to the diagnostic core.
 *
 * The phone app already runs the core on loopback and talks to it over HTTP;
 * the car screen is one more client of the same API, so nothing about reading
 * a vehicle is written twice. It sends no Origin header and names 127.0.0.1 as
 * the host, which is what the core's local-only check expects of a program on
 * this phone (see apps/api/src/local.rs).
 *
 * Every call blocks. Callers run them off the main thread.
 */
class CoreClient(private val base: String = "http://127.0.0.1:8787/api/v1") {

    /** What the car screen needs to know before it can show anything. */
    data class Status(val reachable: Boolean, val connected: Boolean, val vin: String?)

    /** One tile of the saved dashboard. */
    data class Tile(val signal: String, val low: Double?, val high: Double?)

    /** One reading, ready to print. */
    data class Reading(val name: String, val number: Double?, val text: String, val unit: String?)

    /** One fault code. */
    data class Code(val code: String, val status: String, val description: String?)

    /** Whether the core answers, and whether a car is connected to it. */
    fun status(): Status = try {
        val a = get("/adapter")
        val vehicle = a.optJSONObject("vehicle")
        val vin = vehicle?.optString("vin")?.takeIf { it.isNotBlank() && it != "null" }
        Status(reachable = true, connected = a.optBoolean("connected", false), vin = vin)
    } catch (e: Exception) {
        Status(reachable = false, connected = false, vin = null)
    }

    /**
     * The module to read live data and codes from: the engine computer.
     *
     * The first module that answers OBD-II, preferring the usual engine
     * address. Body modules do not answer OBD-II and would return nothing.
     */
    fun engineModule(): String? {
        val modules = get("/modules").optJSONArray("modules") ?: return null
        var first: String? = null
        for (i in 0 until modules.length()) {
            val m = modules.getJSONObject(i)
            if (!m.optBoolean("answers_obd2", true)) continue
            val key = m.optString("module_key")
            if (key.isEmpty()) continue
            if (key.contains("7E8")) return key
            if (first == null) first = key
        }
        return first
    }

    /**
     * The tiles marked for the car screen, at most [max]. When nothing is
     * saved for this car, the four readings the phone also starts on.
     */
    fun carTiles(vin: String?, max: Int = 6): List<Tile> {
        val path = if (vin != null) "/dashboard?vin=$vin" else "/dashboard"
        val tiles = get(path).optJSONArray("tiles") ?: JSONArray()
        val out = mutableListOf<Tile>()
        for (i in 0 until tiles.length()) {
            val t = tiles.getJSONObject(i)
            if (!t.optBoolean("car", false)) continue
            out += Tile(t.getString("signal"), t.numberOrNull("low"), t.numberOrNull("high"))
            if (out.size == max) break
        }
        if (out.isNotEmpty()) return out
        return listOf("engine_rpm", "coolant_temp", "vehicle_speed", "engine_load").map { Tile(it, null, null) }
    }

    /** Read these signals once, by signal id. A signal the car did not answer is absent. */
    fun read(module: String, signals: List<String>): Map<String, Reading> {
        val body = JSONObject().put("signals", JSONArray(signals))
        val result = post("/modules/${enc(module)}/read", body)
        val values = result.optJSONArray("values") ?: return emptyMap()
        val out = mutableMapOf<String, Reading>()
        for (i in 0 until values.length()) {
            val v = values.getJSONObject(i)
            val scalar = v.optJSONObject("value") ?: continue
            val number = when (scalar.optString("type")) {
                "number", "integer" -> scalar.optDouble("value")
                else -> null
            }
            val text = when {
                number == null -> scalar.opt("value")?.toString() ?: "?"
                number % 1.0 == 0.0 -> number.toLong().toString()
                else -> String.format("%.1f", number)
            }
            val unit = v.optString("unit").takeIf { it.isNotBlank() && it != "null" }
            out[v.optString("signal_id")] = Reading(v.optString("name"), number, text, unit)
        }
        return out
    }

    /** The codes stored in this module, read from the car now. */
    fun codes(module: String): List<Code> {
        val result = get("/modules/${enc(module)}/dtcs")
        val dtcs = result.optJSONObject("data")?.optJSONArray("dtcs") ?: return emptyList()
        return (0 until dtcs.length()).map { i ->
            val d = dtcs.getJSONObject(i)
            Code(
                d.optString("code"),
                d.optString("status"),
                d.optString("description").takeIf { it.isNotBlank() && it != "null" },
            )
        }
    }

    private fun get(path: String): JSONObject = call("GET", path, null)

    private fun post(path: String, body: JSONObject): JSONObject = call("POST", path, body)

    private fun call(method: String, path: String, body: JSONObject?): JSONObject {
        val conn = URL(base + path).openConnection() as HttpURLConnection
        try {
            conn.requestMethod = method
            conn.connectTimeout = 2_000
            // A code read can take several seconds on a slow adapter.
            conn.readTimeout = 20_000
            conn.setRequestProperty("Accept", "application/json")
            if (body != null) {
                conn.doOutput = true
                conn.setRequestProperty("Content-Type", "application/json")
                conn.outputStream.use { it.write(body.toString().toByteArray()) }
            }
            val ok = conn.responseCode in 200..299
            val text = (if (ok) conn.inputStream else conn.errorStream)?.bufferedReader()?.use { it.readText() } ?: "{}"
            val json = JSONObject(text)
            if (!ok) {
                val message = json.optJSONObject("error")?.optString("message") ?: "HTTP ${conn.responseCode}"
                throw CoreException(message)
            }
            return json
        } finally {
            conn.disconnect()
        }
    }

    private fun enc(s: String) = java.net.URLEncoder.encode(s, "UTF-8")

    private fun JSONObject.numberOrNull(key: String): Double? =
        if (isNull(key) || !has(key)) null else optDouble(key).takeIf { !it.isNaN() }
}

/** The core answered, and the answer was "no", with its reason. */
class CoreException(message: String) : Exception(message)
