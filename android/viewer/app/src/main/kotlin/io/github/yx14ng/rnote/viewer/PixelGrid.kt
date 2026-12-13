package io.github.yx14ng.rnote.viewer

import kotlin.math.round

/**
 * [coordinate] moved to the nearest whole screen pixel at [zoom]: views whose corners are
 * whole pixels apart let the native side move the last frame instead of drawing a new one.
 */
internal fun onPixelGrid(coordinate: Double, zoom: Double): Double = round(coordinate * zoom) / zoom
