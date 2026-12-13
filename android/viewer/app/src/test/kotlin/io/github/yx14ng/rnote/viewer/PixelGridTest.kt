package io.github.yx14ng.rnote.viewer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.roundToLong

/** The view's corner stays on whole screen pixels, so a moved view moves the last frame. */
class PixelGridTest {
    private fun isWholePixel(value: Double) = abs(value - value.roundToLong()) < 1e-9

    @Test
    fun aCornerLandsOnAWholePixel() {
        val zoom = 1.5

        val snapped = onPixelGrid(13.4, zoom)

        assertEquals(20.0, snapped * zoom, 1e-9)
    }

    @Test
    fun twoCornersAreWholePixelsApart() {
        val zoom = 2.3317

        val step = (onPixelGrid(1_234.567, zoom) - onPixelGrid(1_229.031, zoom)) * zoom

        assertTrue("step $step", isWholePixel(step))
    }

    @Test
    fun theCornerMovesHalfAPixelAtMost() {
        val zoom = 3.7
        for (x in listOf(0.0, 0.1, 10.13, -55.555, 98_765.4321)) {
            assertTrue("x $x", abs(onPixelGrid(x, zoom) - x) * zoom <= 0.5 + 1e-9)
        }
    }
}
