package dev.octara.host;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;
import androidx.activity.ComponentActivity;
import androidx.annotation.Keep;
import androidx.lifecycle.DefaultLifecycleObserver;
import androidx.lifecycle.LifecycleOwner;

@Keep
final class OctaraScreenCapture implements DefaultLifecycleObserver {
    private final ComponentActivity activity;
    private final Activity.ScreenCaptureCallback callback = OctaraScreenCapture::captured;

    private OctaraScreenCapture(ComponentActivity activity) {
        this.activity = activity;
    }

    static void watch(ComponentActivity activity) {
        if (activity.checkSelfPermission(Manifest.permission.DETECT_SCREEN_CAPTURE) == PackageManager.PERMISSION_GRANTED) {
            activity.getLifecycle().addObserver(new OctaraScreenCapture(activity));
        }
    }

    @Override public void onStart(LifecycleOwner owner) {
        activity.registerScreenCaptureCallback(activity.getMainExecutor(), callback);
    }

    @Override public void onStop(LifecycleOwner owner) {
        activity.unregisterScreenCaptureCallback(callback);
    }

    private static native void captured();
}
