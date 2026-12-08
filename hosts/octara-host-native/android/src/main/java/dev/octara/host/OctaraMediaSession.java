package dev.octara.host;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.Looper;
import androidx.annotation.Keep;

/** Publishes authored playback state to Android's media controls. */
@Keep
public final class OctaraMediaSession {
    private static final String CHANNEL = "octara.media";
    private final MediaSession session;
    private final NotificationManager notifications;
    private final Notification.Builder notification;
    private final int notificationId;
    private boolean closed;

    public static OctaraMediaSession open(Activity activity, long id) {
        return new OctaraMediaSession(activity, id);
    }

    private OctaraMediaSession(Activity activity, long id) {
        notifications = activity.getSystemService(NotificationManager.class);
        notifications.createNotificationChannel(new NotificationChannel(CHANNEL, "Media playback", NotificationManager.IMPORTANCE_LOW));
        notificationId = Long.hashCode(id);
        session = new MediaSession(activity, "Octara");
        var launch = new Intent(activity, activity.getClass()).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        var content = PendingIntent.getActivity(activity, 0, launch, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        session.setSessionActivity(content);
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { send(0, 0); }
            @Override public void onPause() { send(1, 0); }
            @Override public void onStop() { send(2, 0); }
            @Override public void onSkipToNext() { send(3, 0); }
            @Override public void onSkipToPrevious() { send(4, 0); }
            @Override public void onSeekTo(long position) { send(5, position); }

            private void send(int action, long position) {
                if (!closed) transport(id, action, position);
            }
        }, new Handler(Looper.getMainLooper()));
        notification = new Notification.Builder(activity, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setContentIntent(content)
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()));
    }

    public void update(String title, String artist, String album, int playback, long durationMs, long positionMs,
                       boolean next, boolean previous) {
        if (closed) return;
        var metadata = new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, album);
        if (durationMs >= 0) metadata.putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs);
        session.setMetadata(metadata.build());
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP;
        if (durationMs >= 0) actions |= PlaybackState.ACTION_SEEK_TO;
        if (next) actions |= PlaybackState.ACTION_SKIP_TO_NEXT;
        if (previous) actions |= PlaybackState.ACTION_SKIP_TO_PREVIOUS;
        int state = switch (playback) {
            case 1 -> PlaybackState.STATE_PAUSED;
            case 2 -> PlaybackState.STATE_PLAYING;
            default -> PlaybackState.STATE_STOPPED;
        };
        session.setPlaybackState(new PlaybackState.Builder()
            .setActions(actions)
            .setState(state, positionMs, state == PlaybackState.STATE_PLAYING ? 1f : 0f)
            .build());
        session.setActive(true);
        if (state == PlaybackState.STATE_STOPPED) notifications.cancel(CHANNEL, notificationId);
        else notifications.notify(CHANNEL, notificationId, notification.setContentTitle(title).setContentText(artist).build());
    }

    public void close() {
        if (closed) return;
        closed = true;
        session.setCallback(null);
        session.release();
        notifications.cancel(CHANNEL, notificationId);
    }

    private static native void transport(long id, int action, long positionMs);
}
