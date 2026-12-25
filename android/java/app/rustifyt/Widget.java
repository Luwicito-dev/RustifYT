package app.rustifyt;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import android.os.Bundle;
import android.widget.RemoteViews;

/** The player on the home screen, as a bar and as a disc. They only change when the song does
 * or its heart: they cost no battery by themselves. */
public class Widget extends AppWidgetProvider {
    /** What they show. */
    static final class Song {
        String title = "", by = "", from = "";
        Bitmap cover;
        boolean playing, running, liked, loved;
    }

    private static Song last = new Song();

    @Override
    public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        // Put there while a song plays, it shows it at once.
        if (!PlayService.tell(c)) show(c, kept(c));
    }

    @Override
    public void onAppWidgetOptionsChanged(Context c, AppWidgetManager m, int id, Bundle options) {
        onUpdate(c, m, new int[] {id});
    }

    /** The last song, for when the phone starts again or Android closed the app. */
    static void keep(Context c, org.json.JSONObject now) {
        c.getSharedPreferences("widget", Context.MODE_PRIVATE).edit().putString("song", now.toString()).apply();
    }

    private static Song kept(Context c) {
        if (!last.title.isEmpty()) return last;
        Song s = new Song();
        try {
            org.json.JSONObject o = new org.json.JSONObject(c.getSharedPreferences("widget", Context.MODE_PRIVATE).getString("song", "{}"));
            s.title = o.optString("title");
            s.by = o.optString("by");
            s.from = o.optString("from");
            s.liked = o.optBoolean("loved");
            s.loved = o.optBoolean("adored");
            String art = o.optString("art");
            if (!art.isEmpty()) s.cover = android.graphics.BitmapFactory.decodeFile(art);
        } catch (org.json.JSONException ignored) {
            // Then without a song.
        }
        return s;
    }

    /** Nobody is there to move the music: the buttons open the app from now on. */
    static void asleep(Context c) {
        Song s = kept(c);
        s.playing = s.running = false;
        show(c, s);
    }

    static void show(Context c, Song s) {
        last = s;
        AppWidgetManager m = AppWidgetManager.getInstance(c);
        if (m == null) return;
        int[] bars = m.getAppWidgetIds(new ComponentName(c, Widget.class));
        int[] discs = m.getAppWidgetIds(new ComponentName(c, Disc.class));
        if (bars.length > 0) m.updateAppWidget(bars, bar(c, s));
        for (int id : discs) m.updateAppWidget(id, disc(c, s, m.getAppWidgetOptions(id)));
    }

    private static PendingIntent open(Context c) {
        return PendingIntent.getActivity(c, 10, new Intent(c, MainActivity.class).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), PendingIntent.FLAG_IMMUTABLE);
    }

    /** With the app running the buttons move the music; without it, they all open it. */
    private static PendingIntent press(Context c, Song s, String what, int code) {
        if (!s.running) return open(c);
        return PendingIntent.getBroadcast(c, code, new Intent(c, Press.class).putExtra("press", what), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    private static RemoteViews bar(Context c, Song s) {
        RemoteViews v = new RemoteViews(c.getPackageName(), R.layout.widget);
        v.setTextViewText(R.id.title, s.title.isEmpty() ? "RustifYT" : s.title);
        v.setTextViewText(R.id.by, s.by);
        if (s.cover != null) v.setImageViewBitmap(R.id.cover, rounded(s.cover, 192, 0.14f));
        else v.setImageViewResource(R.id.cover, R.mipmap.icon);
        // The whole card takes the colour of the cover.
        int back = colour(s.cover);
        v.setInt(R.id.tint, "setColorFilter", back);
        v.setImageViewBitmap(R.id.back, skip(false));
        v.setImageViewBitmap(R.id.next, skip(true));
        v.setImageViewBitmap(R.id.play, round(0xFFECEAEA, back, s.playing, 0.5f));
        v.setImageViewBitmap(R.id.logo, logo(s.from));
        v.setOnClickPendingIntent(R.id.all, open(c));
        v.setOnClickPendingIntent(R.id.back, press(c, s, "back", 11));
        v.setOnClickPendingIntent(R.id.play, press(c, s, s.playing ? "pause" : "play", s.playing ? 12 : 13));
        v.setOnClickPendingIntent(R.id.next, press(c, s, "next", 14));
        return v;
    }

    private static RemoteViews disc(Context c, Song s, Bundle options) {
        RemoteViews v = new RemoteViews(c.getPackageName(), R.layout.disc);
        // Kept square, so the buttons stay on the edge of the circle.
        int w = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH), h = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT);
        if (w > 0 && h > 0) {
            float d = c.getResources().getDisplayMetrics().density;
            int side = (int) (Math.abs(w - h) / 2f * d);
            v.setViewPadding(R.id.all, w > h ? side : 0, h > w ? side : 0, w > h ? side : 0, h > w ? side : 0);
        }
        v.setImageViewBitmap(R.id.cover, s.cover != null ? rounded(s.cover, 384, 0.5f) : rounded(plain(), 384, 0.5f));
        int tone = colour(s.cover);
        float[] hsv = new float[3];
        Color.colorToHSV(tone, hsv);
        // A pale shade of the cover for the buttons, and a deep one for what's on them.
        int pale = Color.HSVToColor(new float[] {hsv[0], Math.min(hsv[1], 0.16f), 0.99f});
        int deep = Color.HSVToColor(new float[] {hsv[0], Math.min(1f, hsv[1] + 0.05f), 0.38f});
        v.setImageViewBitmap(R.id.play, square(pale, deep, s.playing));
        v.setImageViewBitmap(R.id.heart, heart(pale, deep, s.liked, s.loved));
        v.setOnClickPendingIntent(R.id.cover, open(c));
        v.setOnClickPendingIntent(R.id.play, press(c, s, s.playing ? "pause" : "play", s.playing ? 12 : 13));
        v.setOnClickPendingIntent(R.id.heart, press(c, s, "heart", 15));
        return v;
    }

    private static Paint paint(int colour) {
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        p.setColor(colour);
        return p;
    }

    private static Bitmap blank(int side) {
        return Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
    }

    /** Play, or the two bars of pause, centred and `size` of the side tall. */
    private static void mark(Canvas g, int side, int colour, boolean playing, float size) {
        float m = side / 2f, t = side * size / 2f;
        Paint p = paint(colour);
        if (playing) {
            float w = t * 0.46f, gap = t * 0.28f;
            g.drawRoundRect(m - gap - w, m - t * 0.8f, m - gap, m + t * 0.8f, w * 0.25f, w * 0.25f, p);
            g.drawRoundRect(m + gap, m - t * 0.8f, m + gap + w, m + t * 0.8f, w * 0.25f, w * 0.25f, p);
        } else {
            Path path = new Path();
            path.moveTo(m - t * 0.52f, m - t * 0.82f);
            path.lineTo(m + t * 0.82f, m);
            path.lineTo(m - t * 0.52f, m + t * 0.82f);
            path.close();
            softly(p, side * 0.035f);
            g.drawPath(path, p);
        }
    }

    /** Fills and also goes round the edge, so the corners aren't needles. */
    private static void softly(Paint p, float width) {
        p.setStyle(Paint.Style.FILL_AND_STROKE);
        p.setStrokeJoin(Paint.Join.ROUND);
        p.setStrokeWidth(width);
    }

    private static Bitmap round(int back, int front, boolean playing, float size) {
        Bitmap out = blank(144);
        Canvas g = new Canvas(out);
        g.drawCircle(72, 72, 72, paint(back));
        mark(g, 144, front, playing, size);
        return out;
    }

    private static Bitmap square(int back, int front, boolean playing) {
        Bitmap out = blank(192);
        Canvas g = new Canvas(out);
        g.drawRoundRect(0, 0, 192, 192, 66, 66, paint(back));
        mark(g, 192, front, playing, 0.34f);
        return out;
    }

    private static Bitmap skip(boolean next) {
        Bitmap out = blank(120);
        Canvas g = new Canvas(out);
        if (!next) g.scale(-1, 1, 60, 60);
        Paint p = paint(0xFFECEAEA);
        Path path = new Path();
        path.moveTo(30, 34);
        path.lineTo(72, 60);
        path.lineTo(30, 86);
        path.close();
        softly(p, 7);
        g.drawPath(path, p);
        g.drawRoundRect(78, 30, 92, 90, 4, 4, paint(0xFFECEAEA));
        return out;
    }

    /** A heart as wide as `w`, with its middle at x, y. */
    private static Path heartAt(float x, float y, float w) {
        Path p = new Path();
        p.moveTo(x, y + w * 0.42f);
        p.cubicTo(x - w * 0.72f, y - w * 0.02f, x - w * 0.46f, y - w * 0.62f, x, y - w * 0.22f);
        p.cubicTo(x + w * 0.46f, y - w * 0.62f, x + w * 0.72f, y - w * 0.02f, x, y + w * 0.42f);
        p.close();
        return p;
    }

    /** Empty, liked, or two hearts for the ones that are loved. */
    private static Bitmap heart(int back, int front, boolean liked, boolean loved) {
        Bitmap out = blank(168);
        Canvas g = new Canvas(out);
        g.drawCircle(84, 84, 84, paint(back));
        Paint p = paint(front);
        if (loved) {
            g.drawPath(heartAt(70, 90, 64), p);
            // The second one is cut out of the first with the colour of the button.
            Paint edge = paint(back);
            softly(edge, 10);
            g.drawPath(heartAt(108, 70, 46), edge);
            g.drawPath(heartAt(108, 70, 46), p);
        } else {
            if (!liked) {
                p.setStyle(Paint.Style.STROKE);
                p.setStrokeWidth(8);
                p.setStrokeJoin(Paint.Join.ROUND);
            }
            g.drawPath(heartAt(84, 86, 72), p);
        }
        return out;
    }

    private static Bitmap plain() {
        Bitmap out = blank(64);
        out.eraseColor(0xFF2E2750);
        return out;
    }

    /** The cover's, dark enough for white letters. */
    private static int colour(Bitmap cover) {
        if (cover == null) return 0xFF2E2750;
        // The strong colours count for more than the greys, or everything comes out muddy.
        Bitmap small = Bitmap.createScaledBitmap(cover, 16, 16, true);
        float[] hsv = new float[3];
        float r = 0, g = 0, b = 0, all = 0;
        for (int i = 0; i < 256; i++) {
            int at = small.getPixel(i % 16, i / 16);
            Color.colorToHSV(at, hsv);
            float w = 0.02f + hsv[1] * hsv[1] * hsv[2];
            r += w * Color.red(at);
            g += w * Color.green(at);
            b += w * Color.blue(at);
            all += w;
        }
        Color.RGBToHSV((int) (r / all), (int) (g / all), (int) (b / all), hsv);
        hsv[1] = hsv[1] < 0.12f ? hsv[1] : Math.max(0.35f, Math.min(0.62f, hsv[1]));
        hsv[2] = Math.max(0.34f, Math.min(0.58f, hsv[2]));
        return Color.HSVToColor(hsv);
    }

    /** RustifYT's own mark: green when it sounds from Spotify, red from YouTube, both halves otherwise. */
    private static Bitmap logo(String from) {
        Bitmap out = blank(96);
        Canvas g = new Canvas(out);
        int green = 0xFF1ED760, red = 0xFFFF2D46;
        g.drawCircle(48, 48, 48, paint(from.equals("youtube") ? red : green));
        if (!from.equals("youtube") && !from.equals("spotify")) g.drawArc(0, 0, 96, 96, -90, 180, true, paint(red));
        Paint white = paint(Color.WHITE);
        float[] tall = {16, 34, 52, 30, 14};
        for (int i = 0; i < 5; i++) {
            float x = 24 + i * 12;
            g.drawRoundRect(x - 3.5f, 48 - tall[i] / 2, x + 3.5f, 48 + tall[i] / 2, 3.5f, 3.5f, white);
        }
        return out;
    }

    /** The middle square of the picture, `side` pixels, its corners `corner` of the side. */
    private static Bitmap rounded(Bitmap b, int side, float corner) {
        int cut = Math.min(b.getWidth(), b.getHeight());
        BitmapShader shader = new BitmapShader(b, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        Matrix m = new Matrix();
        m.setTranslate(-(b.getWidth() - cut) / 2f, -(b.getHeight() - cut) / 2f);
        m.postScale(side / (float) cut, side / (float) cut);
        shader.setLocalMatrix(m);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        p.setShader(shader);
        Bitmap out = blank(side);
        new Canvas(out).drawRoundRect(new RectF(0, 0, side, side), side * corner, side * corner, p);
        return out;
    }

    /** The round one. */
    public static final class Disc extends Widget {
    }

    /** A button of the widget. If the system closed the app meanwhile, there is nobody to tell. */
    public static final class Press extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent i) {
            String what = i.getStringExtra("press");
            if (Bridge.main != null) {
                if (what != null) Bridge.event("media", what);
                return;
            }
            asleep(c);
            try {
                c.startActivity(new Intent(c, MainActivity.class).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } catch (RuntimeException e) {
                // Android may not let it: the next press opens it.
            }
        }
    }
}
