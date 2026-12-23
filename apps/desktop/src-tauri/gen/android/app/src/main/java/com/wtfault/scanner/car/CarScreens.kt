package com.wtfault.scanner.car

import android.content.Intent
import androidx.car.app.model.ParkedOnlyOnClickListener
import com.wtfault.scanner.MainActivity
import android.os.Handler
import android.os.Looper
import androidx.car.app.CarAppService
import androidx.car.app.CarContext
import androidx.car.app.Screen
import androidx.car.app.Session
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.CarColor
import androidx.car.app.model.CarIcon
import androidx.car.app.model.GridItem
import androidx.car.app.model.GridTemplate
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.MessageTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.car.app.validation.HostValidator
import androidx.core.graphics.drawable.IconCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import com.wtfault.scanner.BuildConfig
import com.wtfault.scanner.R
import java.util.concurrent.Executors

// The Android Auto screen: the saved dashboard's car-screen tiles, and the
// fault codes. Sideloaded only (docs/ANDROID.md says why), declared as an IoT
// app because a scanner is not a category Google takes.
//
// Everything is read from the core the phone app already runs. The car screen
// never opens the adapter itself: two owners of one Bluetooth socket is how a
// link ends up half-closed. If the phone has not connected, it says so.

/** Entry point Android Auto binds to. */
class WtfaultCarAppService : CarAppService() {
    override fun createHostValidator(): HostValidator =
        if (BuildConfig.DEBUG) {
            HostValidator.ALLOW_ALL_HOSTS_VALIDATOR
        } else {
            HostValidator.Builder(applicationContext)
                .addAllowedHosts(androidx.car.app.R.array.hosts_allowlist_sample)
                .build()
        }

    override fun onCreateSession(): Session = object : Session() {
        override fun onCreateScreen(intent: Intent): Screen = HomeScreen(carContext)
    }
}

/** Blocking calls run here, one at a time, so the adapter is never asked twice at once. */
private val worker = Executors.newSingleThreadExecutor()
private val main = Handler(Looper.getMainLooper())

private const val NOT_CONNECTED =
    "Open WTFault on your phone and connect to the adapter. The car screen shows what the phone is reading."
private const val NO_CORE =
    "WTFault isn't running on your phone. Open it there, connect to the adapter, then come back."

private fun icon(ctx: CarContext, res: Int, tint: CarColor? = null): CarIcon {
    val b = CarIcon.Builder(IconCompat.createWithResource(ctx, res))
    if (tint != null) b.setTint(tint)
    return b.build()
}

/** The first screen: where to go, or why there is nothing yet. */
class HomeScreen(ctx: CarContext) : Screen(ctx) {
    private val core = CoreClient()
    private var status: CoreClient.Status? = null

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = refresh()
        })
    }

    private fun refresh() {
        worker.execute {
            val s = core.status()
            main.post {
                status = s
                invalidate()
            }
        }
    }

    override fun onGetTemplate(): Template {
        val s = status ?: return ListTemplate.Builder().setLoading(true).setTitle("WTFault").build()
        if (!s.reachable || !s.connected) {
            return MessageTemplate.Builder(if (s.reachable) NOT_CONNECTED else NO_CORE)
                .setTitle("WTFault")
                .setIcon(icon(carContext, R.drawable.ic_instrument_rpm, CarColor.BLUE))
                .addAction(Action.Builder().setTitle("Try again").setOnClickListener { refresh() }.build())
                .build()
        }
        val list = ItemList.Builder()
            .addItem(
                Row.Builder()
                    .setTitle("Live dashboard")
                    .addText("The readings you marked for the car screen")
                    .setImage(icon(carContext, R.drawable.ic_instrument_rpm, CarColor.BLUE))
                    .setBrowsable(true)
                    .setOnClickListener { screenManager.push(DashboardScreen(carContext, s)) }
                    .build(),
            )
            .addItem(
                Row.Builder()
                    .setTitle("Fault codes")
                    .addText("What the engine computer has stored")
                    .setImage(icon(carContext, R.drawable.ic_instrument_engine, CarColor.YELLOW))
                    .setBrowsable(true)
                    .setOnClickListener { screenManager.push(CodesScreen(carContext)) }
                    .build(),
            )
            .addItem(Row.Builder().setTitle("Warnings").addText("Limits on your saved dashboard")
                .setImage(icon(carContext, R.drawable.ic_instrument_alert, CarColor.RED))
                .setBrowsable(true).setOnClickListener { screenManager.push(DashboardScreen(carContext, s, true)) }.build())
            .addItem(Row.Builder().setTitle("Connection").addText("Phone and adapter")
                .setImage(icon(carContext, R.drawable.ic_instrument_bt, CarColor.GREEN))
                .setBrowsable(true).setOnClickListener { screenManager.push(Notice(carContext, "Connection",
                    "Phone connected to the adapter. Manage connections on your phone while parked.")) }.build())
            .build()
        return ListTemplate.Builder().setTitle("WTFault").setSingleList(list).build()
    }
}

private class Notice(ctx: CarContext, val title: String, val text: String) : Screen(ctx) {
    override fun onGetTemplate(): Template = MessageTemplate.Builder(text)
        .setTitle(title).setHeaderAction(Action.BACK)
        .setIcon(icon(carContext, R.drawable.ic_instrument_phone, CarColor.BLUE)).build()
}

private class LayoutPicker(ctx: CarContext, val layouts: Map<String,List<CoreClient.Tile>>,
    val choose: (String)->Unit) : Screen(ctx) {
    override fun onGetTemplate(): Template {
        val list = ItemList.Builder()
        for ((name, tiles) in layouts) {
            if (tiles.isEmpty()) continue
            list.addItem(Row.Builder().setTitle(name).addText("${tiles.size} readings")
                .setImage(icon(carContext, R.drawable.ic_instrument_grid, CarColor.BLUE))
                .setOnClickListener { choose(name); screenManager.pop() }.build())
        }
        return ListTemplate.Builder().setTitle("Dashboards").setHeaderAction(Action.BACK)
            .setSingleList(list.build()).build()
    }
}

class DashboardScreen(ctx: CarContext, private val vehicle: CoreClient.Status,
    private val warningsOnly: Boolean = false) : Screen(ctx) {
    private var selected: String? = null
    private var title = "Live dashboard"
    private var layouts = emptyMap<String, List<CoreClient.Tile>>()
    private val history = mutableMapOf<String, List<Double>>()
    private val core = CoreClient()
    private var tiles: List<CoreClient.Tile> = emptyList()
    private var module: String? = null
    private var readings: Map<String, CoreClient.Reading> = emptyMap()
    private var problem: String? = null
    @Volatile private var running = false
    /** Bumped on every start, so a loop left over from an earlier start stops. */
    @Volatile private var generation = 0

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                readings = emptyMap()
                history.clear()
                tiles = emptyList()
                running = true
                val g = ++generation
                worker.execute { setUp(g) }
            }

            override fun onStop(owner: LifecycleOwner) {
                running = false
            }
        })
    }

    private fun setUp(g: Int) {
        try {
            val m = core.engineModule() ?: throw CoreException("No engine computer has answered yet. Connect on the phone first.")
            val saved = core.layouts(vehicle.vin)
            main.post {
                if (!running || g != generation) return@post
                module = m
                layouts = saved.presets
                title = selected?.takeIf { !layouts[it].isNullOrEmpty() }
                    ?: layouts.entries.firstOrNull { it.value.isNotEmpty() }?.key ?: saved.active
                tiles = layouts[title].orEmpty()
                problem = null
                invalidate()
                if (tiles.isEmpty()) {
                    problem = "Select a car-screen reading on your phone."
                    invalidate()
                } else worker.execute { poll(g) }
            }
        } catch (e: Exception) {
            show(e, g)
        }
    }

    private fun poll(g: Int) {
        if (!running || g != generation) return
        val m = module ?: return
        try {
            val current = core.status()
            if (!current.connected || current.session != vehicle.session || current.vin != vehicle.vin)
                throw CoreException("Connection changed. Go back and reopen the dashboard.")
            val r = core.read(m, tiles.map { it.signal })
            main.post {
                if (!running || g != generation) return@post
                readings = r
                for ((signal, reading) in r) reading.number?.let {
                    history[signal] = (history[signal].orEmpty() + it).takeLast(18)
                }
                problem = null
                invalidate()
            }
        } catch (e: Exception) {
            show(e, g)
            return
        }
        main.postDelayed({ worker.execute { poll(g) } }, 1_500)
    }

    private fun show(e: Exception, g: Int) {
        main.post {
            if (!running || g != generation) return@post
            problem = if (e is CoreException) e.message else NO_CORE
            invalidate()
        }
    }

    override fun onGetTemplate(): Template {
        problem?.let { message ->
            return MessageTemplate.Builder(message)
                .setTitle("Live dashboard")
                .setHeaderAction(Action.BACK)
                .addAction(Action.Builder().setTitle("Try again").setOnClickListener {
                    val g = ++generation
                    worker.execute { setUp(g) }
                }.build())
                .build()
        }
        if (tiles.isEmpty()) {
            return GridTemplate.Builder().setTitle("Live dashboard").setHeaderAction(Action.BACK).setLoading(true).build()
        }
        val list = ItemList.Builder()
        val gauges = tiles.map { Instrument(it, readings[it.signal]) }
        if (warningsOnly) {
            val warnings = gauges.filter { it.warning != null }
            if (warnings.isEmpty()) {
                val text = if (gauges.any { it.reading?.number == null })
                    "Waiting for readings. Some limits cannot be checked." else "No active warnings on $title."
                return MessageTemplate.Builder(text).setTitle("Warnings").setHeaderAction(Action.BACK).build()
            }
            for (g in warnings) {
                list.addItem(Row.Builder().setTitle(g.reading!!.name + " · " + g.text).addText(g.warning!!)
                    .setImage(icon(carContext, R.drawable.ic_instrument_alert, CarColor.RED)).build())
            }
            return ListTemplate.Builder().setTitle("Warnings").setHeaderAction(Action.BACK)
                .setSingleList(list.build()).build()
        }
        for (g in gauges) {
            val name = g.reading?.name?.takeIf { it.isNotBlank() } ?: g.tile.signal.replace('_', ' ')
            list.addItem(GridItem.Builder().setTitle(g.text)
                .setText(g.warning?.let { "$it · $name" } ?: name)
                .setImage(g.image(carContext, history[g.tile.signal].orEmpty()), GridItem.IMAGE_TYPE_LARGE)
                .build())
        }
        val grid = GridTemplate.Builder().setTitle(title).setHeaderAction(Action.BACK)
            .setSingleList(list.build())
        if (layouts.values.count { it.isNotEmpty() } > 1) {
            grid.setActionStrip(ActionStrip.Builder().addAction(Action.Builder().setTitle("Layouts")
                .setOnClickListener { screenManager.push(LayoutPicker(carContext, layouts) { selected = it }) }
                .build()).build())
        }
        return grid.build()
    }
}

/** The engine computer's stored codes, with what each means. */
class CodesScreen(ctx: CarContext) : Screen(ctx) {
    private val core = CoreClient()
    private var target: Pair<String,String>? = null
    private var codes: List<CoreClient.Code>? = null
    private var problem: String? = null

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = read()
        })
    }

    private fun read() {
        codes = null
        problem = null
        invalidate()
        worker.execute {
            try {
                val m = core.engineModule() ?: throw CoreException("No engine computer has answered yet. Connect on the phone first.")
                val session = core.status().session
                val c = core.codes(m)
                main.post {
                    target = session?.let { m to it }
                    codes = c
                    invalidate()
                }
            } catch (e: Exception) {
                main.post {
                    problem = if (e is CoreException) e.message else NO_CORE
                    invalidate()
                }
            }
        }
    }

    override fun onGetTemplate(): Template {
        problem?.let { message ->
            return MessageTemplate.Builder(message)
                .setTitle("Fault codes")
                .setHeaderAction(Action.BACK)
                .addAction(Action.Builder().setTitle("Try again").setOnClickListener { read() }.build())
                .build()
        }
        val c = codes ?: return ListTemplate.Builder().setTitle("Fault codes").setHeaderAction(Action.BACK).setLoading(true).build()
        val again = ActionStrip.Builder()
            .addAction(Action.Builder().setIcon(icon(carContext, R.drawable.ic_instrument_refresh))
                .setOnClickListener { read() }.build())
        target?.let { (module, session) ->
            again.addAction(Action.Builder().setTitle("Clear codes")
                .setOnClickListener(ParkedOnlyOnClickListener.create {
                    val ready = MainActivity.requestReview(module, session)
                    screenManager.push(Notice(carContext, "Clear codes", if (ready)
                        "Stay parked with the engine off. Review the current codes and confirm on your phone. Nothing has been cleared."
                        else "Open Codes on your phone while parked to review and clear. Nothing has been cleared."))
                }).build())
        }
        if (c.isEmpty()) {
            return MessageTemplate.Builder("No codes stored. The engine computer hasn't written anything down.")
                .setTitle("Fault codes")
                .setHeaderAction(Action.BACK)
                .setIcon(icon(carContext, R.drawable.ic_instrument_check, CarColor.GREEN))
                .addAction(Action.Builder().setTitle("Read again").setOnClickListener { read() }.build())
                .build()
        }
        val list = ItemList.Builder()
        for (code in c) {
            list.addItem(
                Row.Builder()
                    .setTitle("${code.code} · ${code.status}")
                    .setImage(if (code.status == "pending") icon(carContext, R.drawable.ic_instrument_alert, CarColor.BLUE)
                        else icon(carContext, R.drawable.ic_instrument_engine, CarColor.YELLOW))
                    .addText(code.description ?: "Not in the catalog. Ask your mechanic on the phone.")
                    .build(),
            )
        }
        return ListTemplate.Builder()
            .setTitle("Fault codes")
            .setHeaderAction(Action.BACK)
            .setActionStrip(again.build())
            .setSingleList(list.build())
            .build()
    }
}
