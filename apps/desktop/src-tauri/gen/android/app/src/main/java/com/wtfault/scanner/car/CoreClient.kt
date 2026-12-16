package com.wtfault.scanner.car

import com.wtfault.scanner.BuildConfig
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
class CoreClient {
    private val port = if (BuildConfig.APPLICATION_ID.endsWith(".preview")) 8789 else 8787
    private val base = "http://127.0.0.1:$port/api/v1"

    /** What the car screen needs to know before it can show anything. */
    data class Status(val reachable: Boolean, val connected: Boolean, val vin: String?, val session: String? = null)

    /** One tile of the saved dashboard. */
    data class Tile(
        val signal: String, val low: Double?, val high: Double?,
        val color: String = "", val style: String = "dial", val us: Boolean = false,
    )
    data class Layouts(val active: String, val presets: Map<String, List<Tile>>)

    /** One reading, ready to print. */
    data class Reading(val name: String, val number: Double?, val text: String, val unit: String?)

    /** One fault code. */
    data class Code(val code: String, val status: String, val description: String?)

    /** Whether the core answers, and whether a car is connected to it. */
    fun status(): Status = try {
        val a = get("/adapter")
        val vehicle = a.optJSONObject("vehicle")
        val vin = vehicle?.optString("vin")?.takeIf { it.isNotBlank() && it != "null" }
        Status(reachable = true, connected = a.optBoolean("connected", false), vin = vin, session = a.optString("session_id").takeUnless { it.isBlank() || it == "null" })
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

    fun layouts(vin: String?): Layouts {
        val result = get(if (vin != null) "/dashboard?vin=${enc(vin)}" else "/dashboard")
        val name = result.optString("active", "Daily drive")
        fun parse(tiles: JSONArray): List<Tile> {
            val out = mutableListOf<Tile>()
            for (i in 0 until tiles.length()) {
                val t = tiles.optJSONObject(i) ?: continue
                if (!t.optBoolean("car") || t.optString("signal").isBlank()) continue
                out += Tile(t.getString("signal"), t.numberOrNull("low"), t.numberOrNull("high"),
                    t.optString("color"), t.optString("style", "dial"), t.optBoolean("us"))
                if (out.size == 6) break
            }
            return out
        }
        val tiles = result.optJSONArray("tiles") ?: JSONArray()
        val all = linkedMapOf(name to if (tiles.length() == 0)
            listOf("engine_rpm", "vehicle_speed", "coolant_temp", "engine_load").map { Tile(it, null, null) }
            else parse(tiles))
        result.optJSONObject("presets")?.let { saved ->
            for (key in saved.keys()) {
                if (key != name) saved.optJSONArray(key)?.let { all[key] = parse(it) }
            }
        }
        return Layouts(name, all)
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
        val dtcs = result.optJSONObject("data")?.optJSONArray("dtcs") ?: throw CoreException("No code report received. Try again.")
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
            if (!ok || !json.optBoolean("success", true)) {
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
