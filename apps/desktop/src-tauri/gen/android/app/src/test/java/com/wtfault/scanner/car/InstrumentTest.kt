package com.wtfault.scanner.car

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class InstrumentTest {
    private val tile = CoreClient.Tile("coolant_temp", 0.0, 100.0, us = true)
    private fun sample(n: Double) = CoreClient.Reading("Coolant", n, n.toString(), "degC")

    @Test fun comparesRawLimitsAndConvertsOnlyTheDisplay() {
        assertEquals("213.8 °F", Instrument(tile, sample(101.0)).text)
        assertEquals("Above 212 °F", Instrument(tile, sample(101.0)).warning)
        assertEquals("Below 32 °F", Instrument(tile, sample(-1.0)).warning)
        assertNull(Instrument(tile, sample(100.0)).warning)
        assertEquals("100 °C", Instrument(tile.copy(us = false), sample(100.0)).text)
    }

    @Test fun absentReadingIsNotZeroOrAWarning() {
        assertEquals("—", Instrument(tile, null).text)
        assertNull(Instrument(tile, null).warning)
    }

    @Test fun convertsSpeedAndPressure() {
        val speed = CoreClient.Reading("Speed", 100.0, "100", "km/h")
        assertEquals("62.14 mph", Instrument(tile.copy(signal = "vehicle_speed"), speed).text)
        assertEquals("14.5 psi", Instrument(tile.copy(signal = "pressure"), speed.copy(unit = "kPa")).text)
    }
}
