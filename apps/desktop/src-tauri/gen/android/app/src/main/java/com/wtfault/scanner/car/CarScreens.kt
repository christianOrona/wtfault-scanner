package com.wtfault.scanner.car

import android.content.Intent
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
                .setIcon(icon(carContext, R.drawable.ic_car_gauge))
                .addAction(Action.Builder().setTitle("Try again").setOnClickListener { refresh() }.build())
                .build()
        }
        val list = ItemList.Builder()
            .addItem(
                Row.Builder()
                    .setTitle("Live dashboard")
                    .addText("The readings you marked for the car screen")
                    .setImage(icon(carContext, R.drawable.ic_car_gauge))
                    .setBrowsable(true)
                    .setOnClickListener { screenManager.push(DashboardScreen(carContext, s.vin)) }
                    .build(),
            )
            .addItem(
                Row.Builder()
                    .setTitle("Fault codes")
                    .addText("What the engine computer has stored")
                    .setImage(icon(carContext, R.drawable.ic_car_warning))
                    .setBrowsable(true)
                    .setOnClickListener { screenManager.push(CodesScreen(carContext)) }
                    .build(),
            )
            .build()
        return ListTemplate.Builder().setTitle("WTFault").setSingleList(list).build()
    }
}

/**
 * The car-screen tiles of the saved dashboard, read about every 1.5 s.
 *
 * A grid of numbers: templates draw no dials for apps that are not navigation.
 * A tile past the owner's warning limit says so in words and turns its icon
 * red, so a glance needs no legend.
 */
class DashboardScreen(ctx: CarContext, private val vin: String?) : Screen(ctx) {
    private val core = CoreClient()
    private var tiles: List<CoreClient.Tile> = emptyList()
    private var module: String? = null
    private var readings: Map<String, CoreClient.Reading> = emptyMap()
    private var problem: String? = null
    private var running = false
    /** Bumped on every start, so a loop left over from an earlier start stops. */
    private var generation = 0

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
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
            val t = core.carTiles(vin)
            main.post {
                if (!running || g != generation) return@post
                module = m
                tiles = t
                problem = null
                invalidate()
                worker.execute { poll(g) }
            }
        } catch (e: Exception) {
            show(e, g)
        }
    }

    private fun poll(g: Int) {
        if (!running || g != generation) return
        val m = module ?: return
        try {
            val r = core.read(m, tiles.map { it.signal })
            main.post {
                if (!running || g != generation) return@post
                readings = readings + r
                problem = null
                invalidate()
            }
        } catch (e: Exception) {
            show(e, g)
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
        for (t in tiles) {
            val r = readings[t.signal]
            val warn = r?.number?.let { n ->
                when {
                    t.high != null && n > t.high -> "above ${trim(t.high)}"
                    t.low != null && n < t.low -> "below ${trim(t.low)}"
                    else -> null
                }
            }
            val value = r?.let { "${it.text}${it.unit?.let { u -> " $u" } ?: ""}" } ?: "—"
            val name = r?.name?.takeIf { it.isNotBlank() } ?: t.signal.replace('_', ' ')
            list.addItem(
                GridItem.Builder()
                    .setTitle(value)
                    .setText(if (warn != null) "$name · $warn" else name)
                    .setImage(
                        if (warn != null) icon(carContext, R.drawable.ic_car_warning, CarColor.RED)
                        else icon(carContext, R.drawable.ic_car_gauge),
                        GridItem.IMAGE_TYPE_ICON,
                    )
                    .build(),
            )
        }
        return GridTemplate.Builder()
            .setTitle("Live dashboard")
            .setHeaderAction(Action.BACK)
            .setSingleList(list.build())
            .build()
    }

    private fun trim(d: Double) = if (d % 1.0 == 0.0) d.toLong().toString() else d.toString()
}

/** The engine computer's stored codes, with what each means. */
class CodesScreen(ctx: CarContext) : Screen(ctx) {
    private val core = CoreClient()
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
                val c = core.codes(m)
                main.post {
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
            .addAction(Action.Builder().setTitle("Read again").setOnClickListener { read() }.build())
            .build()
        if (c.isEmpty()) {
            return MessageTemplate.Builder("No codes stored. The engine computer hasn't written anything down.")
                .setTitle("Fault codes")
                .setHeaderAction(Action.BACK)
                .addAction(Action.Builder().setTitle("Read again").setOnClickListener { read() }.build())
                .build()
        }
        val list = ItemList.Builder()
        for (code in c) {
            list.addItem(
                Row.Builder()
                    .setTitle("${code.code} · ${code.status}")
                    .addText(code.description ?: "Not in the catalog. Ask your mechanic on the phone.")
                    .build(),
            )
        }
        return ListTemplate.Builder()
            .setTitle("Fault codes")
            .setHeaderAction(Action.BACK)
            .setActionStrip(again)
            .setSingleList(list.build())
            .build()
    }
}
