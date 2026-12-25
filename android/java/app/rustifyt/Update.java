package app.rustifyt;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.net.Uri;
import android.provider.Settings;
import android.widget.Toast;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;

/** Installs the version the app has just brought, and says so once it's in. Android checks
 * that it's signed like this one, and asks the person before touching anything. */
public final class Update extends BroadcastReceiver {
    private static final String KEPT = "package";

    private static String path(Context c) {
        return c.getSharedPreferences("update", Context.MODE_PRIVATE).getString(KEPT, "");
    }

    /** Waiting for the person to allow installing; it goes on by itself when they come back. */
    private static String waiting;

    static void resume(Context c) {
        String path = waiting;
        if (path == null) return;
        waiting = null;
        if (c.getPackageManager().canRequestPackageInstalls()) install(c, path);
    }

    static void install(Context c, String path) {
        // The first time, Android wants to be told that this app may install.
        if (!c.getPackageManager().canRequestPackageInstalls()) {
            waiting = path;
            Toast.makeText(c, "Activa el interruptor y vuelve atrás: la actualización sigue sola", Toast.LENGTH_LONG).show();
            c.startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + c.getPackageName()))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return;
        }
        c.getSharedPreferences("update", Context.MODE_PRIVATE).edit().putString(KEPT, path).apply();
        new Thread(() -> {
            try {
                PackageInstaller packages = c.getPackageManager().getPackageInstaller();
                PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                params.setAppPackageName(c.getPackageName());
                // Once the app has installed itself, Android lets the next ones go without asking.
                if (android.os.Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
                int id = packages.createSession(params);
                File file = new File(path);
                try (PackageInstaller.Session session = packages.openSession(id)) {
                    try (InputStream in = new FileInputStream(file); OutputStream out = session.openWrite("app", 0, file.length())) {
                        byte[] piece = new byte[65536];
                        for (int n; (n = in.read(piece)) > 0;) out.write(piece, 0, n);
                        session.fsync(out);
                    }
                    PendingIntent said = PendingIntent.getBroadcast(c, id, new Intent(c, Update.class),
                            PendingIntent.FLAG_UPDATE_CURRENT | (android.os.Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0));
                    session.commit(said.getIntentSender());
                }
            } catch (Exception e) {
                android.util.Log.e("RustifYT", "update", e);
                Bridge.UI.post(() -> failed(c));
            }
        }).start();
    }

    private static void failed(Context c) {
        Toast.makeText(c, "No se pudo instalar la actualización. Prueba otra vez desde Ajustes", Toast.LENGTH_LONG).show();
    }

    @Override
    public void onReceive(Context c, Intent said) {
        if (Intent.ACTION_MY_PACKAGE_REPLACED.equals(said.getAction())) {
            new File(path(c)).delete();
            try {
                c.startActivity(new Intent(c, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            } catch (Exception e) {
                // Android may not let it open by itself: the notification is there for that.
            }
            NotificationManager m = c.getSystemService(NotificationManager.class);
            m.createNotificationChannel(new NotificationChannel("updates", "Actualizaciones", NotificationManager.IMPORTANCE_DEFAULT));
            m.notify(7, new Notification.Builder(c, "updates")
                    .setSmallIcon(R.drawable.wave)
                    .setContentTitle("RustifYT está actualizada")
                    .setContentText("Toca para abrirla")
                    .setAutoCancel(true)
                    .setContentIntent(PendingIntent.getActivity(c, 0, new Intent(c, MainActivity.class), PendingIntent.FLAG_IMMUTABLE))
                    .build());
            return;
        }
        // Android wants the person's yes: it gives the window to show.
        int how = said.getIntExtra(PackageInstaller.EXTRA_STATUS, -1);
        if (how > PackageInstaller.STATUS_SUCCESS && how != PackageInstaller.STATUS_FAILURE_ABORTED) failed(c);
        if (how == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent ask = said.getParcelableExtra(Intent.EXTRA_INTENT);
            if (ask != null) c.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        }
    }
}
