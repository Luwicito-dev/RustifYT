package app.rustifyt;

import android.app.PendingIntent;
import android.content.Intent;
import android.net.Uri;
import android.service.quicksettings.TileService;

/** "What's playing around me?" from the quick settings, without looking for the app. */
public final class ShazamTile extends TileService {
    @Override
    public void onClick() {
        Intent i = new Intent(this, MainActivity.class).setAction(Intent.ACTION_VIEW).setData(Uri.parse("rustifyt://shazam")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        if (android.os.Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(PendingIntent.getActivity(this, 20, i, PendingIntent.FLAG_IMMUTABLE));
        else startActivityAndCollapse(i);
    }
}
