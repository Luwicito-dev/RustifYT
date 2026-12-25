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
import android.graphics.Paint;
import android.graphics.Shader;
import android.widget.RemoteViews;

/** The player on the home screen. It only changes when the song does: it costs no battery by itself. */
public final class Widget extends AppWidgetProvider {
    @Override
    public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        // Put there while a song plays, it shows it at once.
        if (!PlayService.tell(c)) show(c, "", "", null, false, "", false);
    }

    /** `from` is where it sounds from: "spotify", "youtube" or neither.
     * With the app running its buttons move the music; without it, they all open it. */
    static void show(Context c, String title, String by, Bitmap cover, boolean playing, String from, boolean running) {
        AppWidgetManager m = AppWidgetManager.getInstance(c);
        ComponentName here = new ComponentName(c, Widget.class);
        if (m == null || m.getAppWidgetIds(here).length == 0) return;
        RemoteViews v = new RemoteViews(c.getPackageName(), R.layout.widget);
        PendingIntent open = PendingIntent.getActivity(c, 10, new Intent(c, MainActivity.class).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), PendingIntent.FLAG_IMMUTABLE);
        v.setTextViewText(R.id.title, title.isEmpty() ? "RustifYT" : title);
        v.setTextViewText(R.id.by, by);
        if (cover != null) v.setImageViewBitmap(R.id.cover, round(cover));
        else v.setImageViewResource(R.id.cover, R.mipmap.icon);
        // The whole card takes the colour of the cover.
        v.setInt(R.id.tint, "setColorFilter", colour(cover));
        v.setImageViewBitmap(R.id.logo, logo(from));
        v.setImageViewResource(R.id.play, playing ? R.drawable.pause_dark : R.drawable.play_dark);
        v.setOnClickPendingIntent(R.id.all, open);
        v.setOnClickPendingIntent(R.id.back, running ? press(c, "back", 11) : open);
        v.setOnClickPendingIntent(R.id.play, running ? press(c, playing ? "pause" : "play", playing ? 12 : 13) : open);
        v.setOnClickPendingIntent(R.id.next, running ? press(c, "next", 14) : open);
        m.updateAppWidget(here, v);
    }

    private static PendingIntent press(Context c, String what, int code) {
        return PendingIntent.getBroadcast(c, code, new Intent(c, Press.class).putExtra("press", what), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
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
        hsv[1] = hsv[1] < 0.12f ? hsv[1] : Math.max(0.35f, Math.min(0.65f, hsv[1]));
        hsv[2] = Math.max(0.26f, Math.min(0.46f, hsv[2]));
        return Color.HSVToColor(hsv);
    }

    /** RustifYT's own mark: green when it sounds from Spotify, red from YouTube, both halves otherwise. */
    private static Bitmap logo(String from) {
        int side = 96;
        Bitmap out = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
        Canvas g = new Canvas(out);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        int green = 0xFF1ED760, red = 0xFFFF2D46;
        p.setColor(from.equals("youtube") ? red : green);
        g.drawCircle(48, 48, 48, p);
        if (!from.equals("youtube") && !from.equals("spotify")) {
            p.setColor(red);
            g.drawArc(0, 0, side, side, -90, 180, true, p);
        }
        p.setColor(Color.WHITE);
        float[] tall = {16, 34, 52, 30, 14};
        for (int i = 0; i < 5; i++) {
            float x = 24 + i * 12;
            g.drawRoundRect(x - 3.5f, 48 - tall[i] / 2, x + 3.5f, 48 + tall[i] / 2, 3.5f, 3.5f, p);
        }
        return out;
    }

    private static Bitmap round(Bitmap b) {
        int side = Math.min(256, Math.min(b.getWidth(), b.getHeight()));
        int cut = Math.min(b.getWidth(), b.getHeight());
        Bitmap middle = Bitmap.createBitmap(b, (b.getWidth() - cut) / 2, (b.getHeight() - cut) / 2, cut, cut);
        Bitmap small = Bitmap.createScaledBitmap(middle, side, side, true);
        Bitmap out = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        p.setShader(new BitmapShader(small, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP));
        new Canvas(out).drawRoundRect(0, 0, side, side, side * 0.32f, side * 0.32f, p);
        return out;
    }

    /** A button of the widget. If the system closed the app meanwhile, there is nobody to tell. */
    public static final class Press extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent i) {
            String what = i.getStringExtra("press");
            if (Bridge.main != null && what != null) Bridge.event("media", what);
        }
    }
}
