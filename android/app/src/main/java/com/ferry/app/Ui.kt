package com.ferry.app

import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Resources
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/**
 * The building blocks every screen uses, following the design board (System.dc.html): Inter, light glass cards on a
 * soft wallpaper, tinted icon tiles. Blue = you, green = allowed or connected, red = stop, orange = the agent.
 */
object Ui {
    const val BLUE = 0xFF0A63E8.toInt()
    const val GREEN = 0xFF0B7A52.toInt()
    const val RED = 0xFFD92D20.toInt()
    const val AGENT = 0xFFFF8A1F.toInt()
    const val INK = 0xFF11151C.toInt()
    const val INK2 = 0xFF3A4250.toInt()
    const val INK3 = 0xFF4F5866.toInt()

    fun dp(v: Int) = (v * Resources.getSystem().displayMetrics.density).toInt()

    // ---- Type: Inter, in the weights the board uses ----

    private val faces = HashMap<Int, Typeface>()

    fun inter(ctx: Context, weight: Int): Typeface = faces.getOrPut(weight) {
        try {
            Typeface.Builder(ctx.applicationContext.assets, "fonts/Inter.ttf").setFontVariationSettings("'wght' $weight").build() ?: Typeface.DEFAULT
        } catch (e: Exception) {
            Typeface.DEFAULT
        }
    }

    fun text(ctx: Context, s: String, sp: Float = 15f, color: Int = INK2, bold: Boolean = false, mono: Boolean = false, weight: Int = if (bold) 700 else 400) = TextView(ctx).apply {
        text = s
        textSize = sp
        setTextColor(color)
        typeface = if (mono) Typeface.create(Typeface.MONOSPACE, if (bold) Typeface.BOLD else Typeface.NORMAL) else inter(ctx, weight)
        setLineSpacing(0f, 1.18f)
    }

    // ---- Surfaces ----

    fun shape(fill: Int, radiusDp: Int, strokeColor: Int = 0, strokeDp: Int = 0) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = dp(radiusDp).toFloat()
        if (strokeDp > 0) setStroke(dp(strokeDp), strokeColor)
    }

    private fun blob(color: Int, cx: Float, cy: Float, radiusDp: Int) = GradientDrawable().apply {
        gradientType = GradientDrawable.RADIAL_GRADIENT
        setGradientCenter(cx, cy)
        gradientRadius = dp(radiusDp).toFloat()
        colors = intArrayOf(color, color and 0x00FFFFFF)
    }

    /** The wallpaper: pale blue, with a lavender glow top right, mint bottom left and peach bottom right. */
    fun wallpaper() = LayerDrawable(arrayOf(
        GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(0xFFEAF2FF.toInt(), 0xFFF6F7FF.toInt(), 0xFFFFFFFF.toInt())),
        blob(0xAAD9CCFF.toInt(), 1.0f, 0.0f, 300),
        blob(0x99BDEBDD.toInt(), 0.0f, 0.92f, 300),
        blob(0x99FFD9B8.toInt(), 1.0f, 1.0f, 280),
    ))

    /** A scrolling page on the wallpaper. Put your views into the returned column. */
    fun page(ctx: Context): Pair<ScrollView, LinearLayout> {
        val col = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(46), dp(18), dp(28))
        }
        val scroll = ScrollView(ctx).apply {
            background = wallpaper()
            isFillViewport = true
            addView(col)
        }
        return scroll to col
    }

    /** A white glass card: 20dp corners, hairline edge, soft shadow. */
    fun card(ctx: Context): LinearLayout = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        background = shape(0xF2FFFFFF.toInt(), 20, 0xFFFFFFFF.toInt(), 1)
        elevation = dp(5).toFloat()
        setPadding(dp(16), dp(14), dp(16), dp(14))
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(12) }
    }

    fun divider(ctx: Context) = View(ctx).apply {
        setBackgroundColor(0x1A11151C)
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)).apply { topMargin = dp(12); bottomMargin = dp(12) }
    }

    fun space(ctx: Context, dp: Int) = View(ctx).apply { layoutParams = LinearLayout.LayoutParams(1, dp(dp)) }

    // ---- Icons ----

    /** A rounded square holding one icon, tinted softly: the board's icon tile. */
    fun tile(ctx: Context, icon: Int, color: Int, sizeDp: Int = 40, radiusDp: Int = 12, solid: Boolean = false) = ImageView(ctx).apply {
        setImageResource(icon)
        setColorFilter(if (solid) Color.WHITE else color)
        scaleType = ImageView.ScaleType.CENTER_INSIDE
        val pad = dp(sizeDp / 4 + 1)
        setPadding(pad, pad, pad, pad)
        background = shape(if (solid) color else (color and 0x00FFFFFF) or 0x1F000000, radiusDp)
        layoutParams = LinearLayout.LayoutParams(dp(sizeDp), dp(sizeDp))
    }

    /** An icon tile, a bold title and a quiet line under it. */
    fun row(ctx: Context, icon: Int, color: Int, title: String, sub: String = ""): LinearLayout = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        addView(tile(ctx, icon, color))
        addView(LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), 0, 0, 0)
            if (sub.isNotEmpty()) addView(text(ctx, sub, 12.5f, INK3))
            addView(text(ctx, title, 16f, INK, weight = 600))
        }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    }

    // ---- Controls ----

    enum class Kind { PRIMARY, SECONDARY, DANGER }

    fun button(ctx: Context, label: String, kind: Kind = Kind.PRIMARY, onClick: () -> Unit) = Button(ctx).apply {
        text = label
        isAllCaps = false
        textSize = 16f
        typeface = inter(ctx, 600)
        minHeight = dp(54)
        minimumHeight = dp(54)
        stateListAnimator = null // no bouncing buttons
        when (kind) {
            Kind.PRIMARY -> { setTextColor(Color.WHITE); background = shape(BLUE, 16) }
            Kind.SECONDARY -> { setTextColor(INK2); background = shape(0xE6FFFFFF.toInt(), 16, 0x1A11151C, 1) }
            Kind.DANGER -> { setTextColor(RED); background = shape(0x1FD92D20, 16, 0x33D92D20, 1) }
        }
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(10) }
        setOnClickListener { onClick() }
    }

    /** A small tinted chip such as "Connected" or "Code matched". */
    fun chip(ctx: Context, s: String, color: Int, dot: Boolean = true) = TextView(ctx).apply {
        text = if (dot) "●  $s" else s
        textSize = 12.5f
        setTextColor(color)
        typeface = inter(ctx, 600)
        background = shape((color and 0x00FFFFFF) or 0x1C000000, 20)
        setPadding(dp(11), dp(4), dp(12), dp(4))
        gravity = Gravity.CENTER
    }

    fun tint(color: Int) = ColorStateList.valueOf(color)
}
