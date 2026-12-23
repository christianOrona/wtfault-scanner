package com.wtfault.scanner.car

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import androidx.car.app.model.CarIcon
import androidx.core.graphics.drawable.IconCompat
import com.wtfault.scanner.R
import java.util.Locale

/** Limits and history always use raw units, even after changing the display. */
internal class Instrument(val tile: CoreClient.Tile, val reading: CoreClient.Reading?) {
    private val value = reading?.number
    private val unit = reading?.unit
    private val conversion = when {
        tile.us && unit in listOf("degC", "°C") -> Triple(1.8, 32.0, "°F")
        tile.us && unit == "km/h" -> Triple(1 / 1.609344, 0.0, "mph")
        tile.us && unit == "kPa" -> Triple(1 / 6.894757, 0.0, "psi")
        else -> Triple(1.0, 0.0, if (unit == "degC") "°C" else unit.orEmpty())
    }
    private fun display(n: Double): String {
        val scaled = n * conversion.first + conversion.second
        val text = String.format(Locale.US, "%.2f", scaled).trimEnd('0').trimEnd('.')
        return (text + " " + conversion.third).trim()
    }
    val text = value?.let(::display) ?: reading?.text ?: "—"
    val warning = when {
        value == null -> null
        tile.high != null && value > tile.high -> "Above " + display(tile.high)
        tile.low != null && value < tile.low -> "Below " + display(tile.low)
        else -> null
    }
    private val signal = tile.signal
    private val spec = when {
        "temp" in signal -> Triple(R.drawable.ic_instrument_temp, "#50D6FF", 130.0)
        "rpm" in signal -> Triple(R.drawable.ic_instrument_rpm, "#50D6FF", 8000.0)
        "speed" in signal -> Triple(R.drawable.ic_instrument_speed, "#48E4BB", 200.0)
        "volt" in signal -> Triple(R.drawable.ic_instrument_bolt, "#B29AFF", 18.0)
        "fuel" in signal -> Triple(R.drawable.ic_instrument_fuel, "#48E4BB", null)
        else -> Triple(R.drawable.ic_instrument_engine, "#FFAE46", null)
    }

    // One small static image per sample. The host owns typography and spacing.
    fun image(context: Context, history: List<Double>): CarIcon {
        val bitmap = Bitmap.createBitmap(160, 160, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        val accent = when {
            warning != null -> Color.rgb(255, 113, 108)
            value == null -> Color.rgb(145, 164, 182)
            else -> Color.parseColor(tile.color.takeIf { it.matches(Regex("#[0-9a-fA-F]{6}")) } ?: spec.second)
        }
        paint.color = Color.rgb(7, 18, 31)
        canvas.drawCircle(80f,80f,79f,paint)
        val max = spec.third ?: if (unit == "%") 100.0 else tile.high
        val min = if (spec.third == null && unit != "%") tile.low ?: 0.0 else 0.0
        val fraction = if (value != null && max != null && max > min)
            ((value - min) / (max - min)).coerceIn(0.0,1.0).toFloat() else null
        paint.style = Paint.Style.STROKE
        paint.strokeCap = Paint.Cap.ROUND
        val track = Color.rgb(44, 65, 87)
        when (tile.style) {
            "number" -> Unit
            "spark" -> if (history.size > 1) {
                val lo = history.minOrNull()!!
                val range = (history.maxOrNull()!! - lo).coerceAtLeast(0.001)
                val path = Path()
                history.forEachIndexed { i, v ->
                    val x = 31f + 98f * i / history.lastIndex
                    val y = 122f - 26f * ((v - lo) / range).toFloat()
                    if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
                }
                paint.color = accent
                paint.strokeWidth = 4f
                canvas.drawPath(path, paint)
            }
            "bar" -> if (fraction != null) {
                paint.strokeWidth = 9f
                paint.color = track
                canvas.drawLine(32f,110f,128f,110f,paint)
                paint.color = accent
                canvas.drawLine(32f,110f,32f+96f*fraction,110f,paint)
            }
            else -> {
                val ring = RectF(11f,11f,149f,149f)
                paint.strokeWidth = 7f
                paint.color = track
                canvas.drawArc(ring,140f,260f,false,paint)
                if (fraction != null) {
                    paint.color = accent
                    canvas.drawArc(ring,140f,260f*fraction,false,paint)
                }
                paint.strokeWidth = 2f
                for (i in 0..32) {
                    paint.color = if (fraction != null && i/32f <= fraction) accent else track
                    canvas.save()
                    canvas.rotate(-130f+i*260f/32,80f,80f)
                    canvas.drawLine(80f,20f,80f,if(i%4==0) 29f else 24f,paint)
                    canvas.restore()
                }
            }
        }
        val y = if (tile.style in listOf("bar","spark")) 61 else 80
        context.getDrawable(spec.first)?.mutate()?.apply {
            setTint(accent)
            setBounds(55,y-25,105,y+25)
            draw(canvas)
        }
        return CarIcon.Builder(IconCompat.createWithBitmap(bitmap)).build()
    }
}
