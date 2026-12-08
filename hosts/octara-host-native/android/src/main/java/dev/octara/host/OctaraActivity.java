package dev.octara.host;

import androidx.activity.ComponentActivity;
import android.content.Intent;
import android.net.Uri;
import android.view.WindowManager;
import android.window.SplashScreenView;
import android.app.AlertDialog;
import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Region;
import android.graphics.RenderNode;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.inputmethod.BaseInputConnection;
import android.widget.TextView;
import android.util.TypedValue;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.inputmethod.InputMethodManager;
import android.widget.DatePicker;
import android.widget.EditText;
import android.widget.ScrollView;
import android.widget.TimePicker;
import android.widget.FrameLayout;
import android.window.BackEvent;
import android.window.OnBackAnimationCallback;
import android.window.OnBackInvokedDispatcher;
import java.time.Instant;
import java.time.LocalDateTime;
import java.time.ZoneId;
import java.time.ZoneOffset;

/** The Activity that owns the Android surface, frame wakeups and focused system editor. */
public final class OctaraActivity extends ComponentActivity implements SurfaceHolder.Callback {
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Runnable pump = () -> {
        scheduledWake = Long.MAX_VALUE;
        if (!this.destroyed) nativePump();
    };
    private FrameLayout root;
    private OctaraSheets sheets;
    private SurfaceView canvas;
    private RenderedEditorBackground editorBackground;
    private EditorLayer editorLayer;
    private EditText editor;
    private EditorAccessory editorAccessory;
    private long editorPeer;
    private boolean editorMultiline;
    private boolean editorAccessoryRequested;
    private AlertDialog modal;
    private SplashScreenView retainedSplash;
    private boolean splashHeld;
    private boolean applyingEditorValue;
    private boolean destroyed;
    private long editorSession;
    private long editorGeneration;
    private boolean editorTextQueued;
    private String editorAuthoredValue;
    private String pendingEditorValue;
    private final java.util.ArrayDeque<String> editorEchoes = new java.util.ArrayDeque<>();
    private long scheduledWake = Long.MAX_VALUE;

    static {
        System.loadLibrary("octara_app");
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        OctaraScreenCapture.watch(this);
        getSplashScreen().setOnExitAnimationListener(view -> {
            if (splashHeld) retainedSplash = view;
            else view.remove();
        });
        getWindow().setDecorFitsSystemWindows(false);
        root = new FrameLayout(this);
        canvas = new SurfaceView(this);
        canvas.getHolder().setFormat(PixelFormat.OPAQUE);
        root.addView(canvas, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        editorLayer = new EditorLayer(this);
        editorLayer.setVisibility(View.GONE);
        editorBackground = new RenderedEditorBackground(this);
        editorLayer.addView(editorBackground, new FrameLayout.LayoutParams(-1, -1));
        editor = new EditText(this);
        editorAccessory = new EditorAccessory(this, this::finishEditorFromAccessory);
        editor.setSingleLine(true);
        editorLayer.addView(editor, new FrameLayout.LayoutParams(-1, -1));
        root.addView(editorLayer, new FrameLayout.LayoutParams(0, 0));
        setContentView(root);
        sheets = new OctaraSheets(this, root);
        nativeStart(root);
        publishAppearance(getResources().getConfiguration());
        editor.setOnFocusChangeListener((view, focused) -> {
            long session = editorSession;
            if (!focused) editorAccessory.setVisibility(View.GONE);
            if (session != 0) ui.post(() -> nativeEditorFocus(session, focused));
        });
        editor.setOnEditorActionListener((view, action, event) -> {
            long session = editorSession;
            if (session == 0 || (editorMultiline && action != android.view.inputmethod.EditorInfo.IME_ACTION_DONE)) return false;
            ui.post(() -> nativeEditorSubmit(session));
            return true;
        });
        editor.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence text, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence text, int start, int before, int count) {
                queueEditorText();
            }
            @Override public void afterTextChanged(Editable text) {}
        });
        installCanvasInput(0, root, canvas);
        canvas.getHolder().addCallback(this);
        getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, new OnBackAnimationCallback() {
            @Override public void onBackStarted(BackEvent event) { sendBack(0, event.getProgress()); }
            @Override public void onBackProgressed(BackEvent event) { sendBack(1, event.getProgress()); }
            @Override public void onBackCancelled() { sendBack(2, 0f); }
            @Override public void onBackInvoked() { sendBack(3, 1f); }
        });
    }

    void installCanvasInput(long peer, FrameLayout content, SurfaceView canvas) {
        canvas.setFocusableInTouchMode(true);
        canvas.setOnTouchListener((view, event) -> {
            int action = event.getActionMasked();
            if (action == MotionEvent.ACTION_MOVE || action == MotionEvent.ACTION_CANCEL) {
                for (int index = 0; index < event.getPointerCount(); index++) sendPointer(peer, event, action, index);
            } else {
                sendPointer(peer, event, action, event.getActionIndex());
            }
            return true;
        });
        AnimatedInsets animatedInsets = new AnimatedInsets(peer, content);
        content.setOnApplyWindowInsetsListener((view, insets) -> {
            if (!animatedInsets.isAnimatingIme()) publishInsets(peer, view, insets);
            return insets;
        });
        content.setWindowInsetsAnimationCallback(animatedInsets);
    }

    private void publishInsets(long peer, View content, WindowInsets insets) {
        var bars = peer == 0 ? insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()) : android.graphics.Insets.NONE;
        var ime = insets.getInsets(WindowInsets.Type.ime());
        nativeInsets(peer, bars.left, bars.top, bars.right, bars.bottom, ime.bottom, content.getResources().getDisplayMetrics().density);
        if (peer == editorPeer) updateEditorAccessory(insets);
        scheduleOctaraPump(0);
    }

    private final class AnimatedInsets extends WindowInsetsAnimation.Callback {
        private final java.util.Set<WindowInsetsAnimation> ime = new java.util.HashSet<>();
        private final long peer;
        private final View content;

        AnimatedInsets(long peer, View content) {
            super(DISPATCH_MODE_CONTINUE_ON_SUBTREE);
            this.peer = peer;
            this.content = content;
        }

        boolean isAnimatingIme() { return !ime.isEmpty(); }

        @Override public void onPrepare(WindowInsetsAnimation animation) {
            if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) ime.add(animation);
        }

        @Override public WindowInsets onProgress(WindowInsets insets, java.util.List<WindowInsetsAnimation> runningAnimations) {
            if (isAnimatingIme()) publishInsets(peer, content, insets);
            return insets;
        }

        @Override public void onEnd(WindowInsetsAnimation animation) {
            if (ime.remove(animation) && ime.isEmpty() && content.getRootWindowInsets() != null) {
                publishInsets(peer, content, content.getRootWindowInsets());
            }
        }
    }

    public void octaraModuleKeepAwake(boolean enabled) {
        if (enabled) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    public void octaraModuleProtectCapture(boolean enabled) {
        if (enabled) getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
    }

    public boolean octaraModuleOpenCustomTab(String url) {
        Uri uri = Uri.parse(url);
        if (!"https".equalsIgnoreCase(uri.getScheme()) && !"http".equalsIgnoreCase(uri.getScheme())) return false;
        Intent tab = new Intent(Intent.ACTION_VIEW, uri);
        Bundle extras = new Bundle();
        extras.putBinder("android.support.customtabs.extra.SESSION", null);
        tab.putExtras(extras);
        try {
            startActivity(tab);
            return true;
        } catch (android.content.ActivityNotFoundException ignored) {
            return false;
        }
    }

    public void octaraModuleHoldSplash(boolean hold) {
        splashHeld = hold;
        if (!hold && retainedSplash != null) {
            retainedSplash.remove();
            retainedSplash = null;
        }
    }

    /** Called by the Rust wake handle, including from background workers. */
    public void scheduleOctaraPump(long delayMillis) {
        ui.post(() -> {
            if (destroyed) return;
            long deadline = SystemClock.uptimeMillis() + Math.max(0, delayMillis);
            if (deadline < scheduledWake) {
                scheduledWake = deadline;
                ui.removeCallbacks(pump);
                ui.postAtTime(pump, deadline);
            }
        });
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {}

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        publishSurface(0, holder.getSurface(), root, width, height);
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        publishSurface(0, null, root, 0, 0);
    }

    void publishSurface(long peer, Surface surface, FrameLayout content, int width, int height) {
        if (destroyed) return;
        nativeSurface(peer, surface, content, width, height, content.getResources().getDisplayMetrics().density);
        scheduleOctaraPump(0);
    }

    public void openOctaraSheet(long peer, float height, boolean partial, boolean handle, float corner) {
        sheets.open(peer, height, partial, handle, corner);
    }

    public void resizeOctaraSheet(long peer, float height) { sheets.resize(peer, height); }
    public void closeOctaraSheet(long peer) { sheets.close(peer); }
    void dismissSheetFromUser(long peer) {
        nativeSheetDismissed(peer);
        scheduleOctaraPump(0);
    }

    @Override protected void onResume() {
        super.onResume();
        nativeActive(true);
    }

    @Override protected void onPause() {
        nativeActive(false);
        super.onPause();
    }

    @Override protected void onDestroy() {
        destroyed = true;
        ui.removeCallbacksAndMessages(null);
        dismissModal();
        octaraModuleHoldSplash(false);
        nativeStop();
        super.onDestroy();
    }

    @Override public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        publishAppearance(config);
    }

    private void publishAppearance(Configuration config) {
        boolean dark = (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        int accent = getColor(dark ? android.R.color.system_accent1_200 : android.R.color.system_accent1_700);
        nativeAppearance(dark, config.fontScale, accent);
    }

    private void sendPointer(long peer, MotionEvent event, int action, int index) {
        nativePointer(peer, action, event.getPointerId(index), event.getX(index), event.getY(index));
        scheduleOctaraPump(0);
    }

    private void sendBack(int phase, float progress) {
        nativeBack(phase, progress);
        scheduleOctaraPump(0);
    }

    private void queueEditorText() {
        if (applyingEditorValue || editorSession == 0 || editorTextQueued) return;
        editorTextQueued = true;
        long session = editorSession;
        long generation = editorGeneration;
        ui.post(() -> {
            if (generation != editorGeneration || session != editorSession) return;
            editorTextQueued = false;
            String value = editor.getText().toString();
            editorEchoes.addLast(value);
            if (editorEchoes.size() > 64) editorEchoes.removeFirst();
            nativeEditorText(session, value);
        });
    }

    private void updateAuthoredEditorValue(String value, boolean newSession) {
        if (!newSession && value.equals(editorAuthoredValue)) return;
        editorAuthoredValue = value;
        if (!newSession && editorEchoes.contains(value)) {
            // A renderer acknowledgement can trail newer input still in the native editor.
            while (!value.equals(editorEchoes.removeFirst())) {}
            return;
        }
        pendingEditorValue = value;
        editorGeneration++;
        editorTextQueued = false;
        editorEchoes.clear();
    }

    public void placeEditor(
        long peer, long session, String value, String label, String hint, String autofill, boolean secure, boolean multiline, boolean accessory,
        int inputKind, int imeAction, int x, int y, int w, int h, int[] clip
    ) {
        FrameLayout content = peer == 0 ? root : sheets.root(peer);
        if (content == null) return;
        boolean newSession = session != editorSession || editorLayer.getParent() != content;
        editorPeer = peer;
        editorMultiline = multiline;
        editorAccessoryRequested = multiline && accessory;
        if (editorAccessoryRequested) editorAccessory.attach(content);
        if (editorLayer.getParent() != content) {
            if (editorLayer.getParent() instanceof ViewGroup previous) previous.removeView(editorLayer);
            content.addView(editorLayer, new FrameLayout.LayoutParams(0, 0));
        }
        editorSession = session;
        FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(w, h);
        params.leftMargin = x;
        params.topMargin = y;
        editorLayer.setLayoutParams(params);
        editorLayer.clip(clip);
        editorLayer.setVisibility(View.VISIBLE);
        editor.setContentDescription(label);
        editor.setHint(hint);
        applyingEditorValue = true;
        if (newSession) {
            int input = switch (inputKind) {
                case 1 -> InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
                case 2 -> InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                case 3 -> InputType.TYPE_CLASS_PHONE;
                case 4 -> InputType.TYPE_CLASS_NUMBER;
                case 5 -> InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_POSTAL_ADDRESS;
                default -> InputType.TYPE_CLASS_TEXT;
            };
            if (secure) input = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
            if (multiline) input |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
            editor.setSingleLine(!multiline);
            editor.setInputType(input);
            int noLearning = secure ? android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING : 0;
            int enter = multiline ? android.view.inputmethod.EditorInfo.IME_FLAG_NO_ENTER_ACTION : 0;
            editor.setImeOptions(imeAction | noLearning | enter);
            editor.setAutofillHints(autofill);
            editor.setBackground(null);
        }
        updateAuthoredEditorValue(value, newSession);
        boolean composing = BaseInputConnection.getComposingSpanStart(editor.getText()) >= 0;
        if (pendingEditorValue != null && (newSession || !composing)) {
            if (!pendingEditorValue.contentEquals(editor.getText())) {
                int selection = editor.getSelectionStart();
                editor.setText(pendingEditorValue);
                editor.setSelection(newSession ? editor.length() : Math.max(0, Math.min(selection, editor.length())));
            }
            pendingEditorValue = null;
        }
        applyingEditorValue = false;
        editorBackground.place(w, h);
        updateEditorAccessory(content.getRootWindowInsets());
        if (newSession) {
            editor.requestFocus();
            getSystemService(InputMethodManager.class).showSoftInput(editor, InputMethodManager.SHOW_IMPLICIT);
        }
    }

    private void updateEditorAccessory(WindowInsets insets) {
        var bounds = getWindowManager().getCurrentWindowMetrics().getBounds();
        editorAccessory.update(insets, bounds, editorAccessoryRequested && editor.hasFocus());
    }

    private void finishEditorFromAccessory() {
        long session = editorSession;
        if (session == 0) return;
        queueEditorText();
        ui.post(() -> { if (session == editorSession) nativeEditorSubmit(session); });
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(editor.getWindowToken(), 0);
        editor.clearFocus();
        scheduleOctaraPump(0);
    }

    public void clearEditor(long session) {
        if (editorSession != session) return;
        editorSession = 0;
        editorAccessoryRequested = false;
        editorAccessory.setVisibility(View.GONE);
        editorGeneration++;
        editorTextQueued = false;
        pendingEditorValue = null;
        editorEchoes.clear();
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(editor.getWindowToken(), 0);
        editor.clearFocus();
        editor.setText("");
        editorLayer.setVisibility(View.GONE);
        if (editorLayer.getParent() instanceof FrameLayout content && content.getChildAt(0) instanceof SurfaceView target) {
            target.requestFocus();
        }
    }

    public void showHostError(String error) {
        dismissModal();
        modal = new AlertDialog.Builder(this)
            .setTitle("Octara could not start")
            .setMessage(error)
            .setPositiveButton(android.R.string.ok, (dialog, which) -> finish())
            .setOnCancelListener(dialog -> finish())
            .create();
        modal.show();
    }

    public void showAlert(long id, String title, String detail, String[] buttons, int[] roles) {
        if (modal != null) {
            ui.post(() -> nativeModalResult(id, 0, false));
            return;
        }
        ModalSelection selection = new ModalSelection();
        AlertDialog.Builder builder = new AlertDialog.Builder(this).setTitle(title);
        if (detail != null) builder.setMessage(detail);
        var choices = new android.widget.LinearLayout(this);
        choices.setOrientation(android.widget.LinearLayout.VERTICAL);
        for (int index = 0; index < buttons.length; index++) {
            int choice = index;
            TextView button = new android.widget.Button(this);
            button.setText(buttons[choice]);
            if (roles[choice] == 2) {
                TypedValue color = new TypedValue();
                if (getTheme().resolveAttribute(android.R.attr.colorError, color, true)) button.setTextColor(color.data);
            }
            button.setOnClickListener(view -> {
                selection.value = (long)choice;
                modal.dismiss();
            });
            choices.addView(button);
        }
        var scroll = new ScrollView(this);
        scroll.addView(choices);
        builder.setView(scroll);
        presentModal(id, builder.create(), selection);
    }

    public void showDate(long id, long initial, long minimum, long maximum, int mode) {
        if (modal != null) {
            ui.post(() -> nativeModalResult(id, 0, false));
            return;
        }
        var start = LocalDateTime.ofInstant(Instant.ofEpochSecond(initial), ZoneOffset.UTC);
        var content = new android.widget.LinearLayout(this);
        content.setOrientation(android.widget.LinearLayout.VERTICAL);
        var date = mode != 1 ? new DatePicker(this) : null;
        var time = mode != 0 ? new TimePicker(this) : null;
        if (date != null) {
            var first = LocalDateTime.ofInstant(Instant.ofEpochSecond(minimum), ZoneOffset.UTC).toLocalDate();
            var last = LocalDateTime.ofInstant(Instant.ofEpochSecond(maximum), ZoneOffset.UTC).toLocalDate();
            ZoneId local = ZoneId.systemDefault();
            date.setMinDate(first.atStartOfDay(local).toInstant().toEpochMilli());
            date.setMaxDate(last.atStartOfDay(local).toInstant().toEpochMilli());
            date.updateDate(start.getYear(), start.getMonthValue() - 1, start.getDayOfMonth());
            content.addView(date);
        }
        if (time != null) {
            time.setIs24HourView(android.text.format.DateFormat.is24HourFormat(this));
            time.setHour(start.getHour());
            time.setMinute(start.getMinute());
            content.addView(time);
        }
        var scroll = new ScrollView(this);
        scroll.addView(content);
        ModalSelection selection = new ModalSelection();
        AlertDialog picker = new AlertDialog.Builder(this).setView(scroll)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(android.R.string.ok, (dialog, which) -> {
                var day = date == null ? start.toLocalDate()
                    : java.time.LocalDate.of(date.getYear(), date.getMonth() + 1, date.getDayOfMonth());
                var clock = time == null ? start.toLocalTime() : java.time.LocalTime.of(time.getHour(), time.getMinute());
                long value = day.atTime(clock).toEpochSecond(ZoneOffset.UTC);
                selection.value = Math.max(minimum, Math.min(maximum, value));
            }).create();
        presentModal(id, picker, selection);
    }

    private void presentModal(long id, AlertDialog dialog, ModalSelection selection) {
        modal = dialog;
        dialog.setOnDismissListener(dismissed -> {
            if (modal == dialog) modal = null;
            Long value = selection.value;
            ui.post(() -> nativeModalResult(id, value == null ? 0 : value, value != null));
        });
        dialog.show();
    }

    public void dismissModal() {
        if (modal == null) return;
        AlertDialog dialog = modal;
        modal = null;
        dialog.setOnDismissListener(null);
        dialog.dismiss();
    }

    private static final class ModalSelection {
        Long value;
    }

    private static final class EditorLayer extends FrameLayout {
        private final Path path = new Path();
        private final Region visible = new Region();

        EditorLayer(Context context) { super(context); }

        void clip(int[] clip) {
            path.reset();
            visible.setEmpty();
            for (int i = 0; i < clip.length; i += 4) {
                path.addRect(clip[i], clip[i + 1], clip[i + 2], clip[i + 3], Path.Direction.CW);
                visible.op(clip[i], clip[i + 1], clip[i + 2], clip[i + 3], Region.Op.UNION);
            }
            invalidate();
        }

        @Override protected void dispatchDraw(Canvas canvas) {
            int saved = canvas.save();
            canvas.clipPath(path);
            super.dispatchDraw(canvas);
            canvas.restoreToCount(saved);
        }

        @Override public boolean dispatchTouchEvent(MotionEvent event) {
            if (event.getActionMasked() == MotionEvent.ACTION_DOWN
                    && !visible.contains((int)event.getX(), (int)event.getY())) return false;
            return super.dispatchTouchEvent(event);
        }
    }

    private static final class RenderedEditorBackground extends View {
        private final RenderNode node = new RenderNode("Octara focused editor");
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);

        RenderedEditorBackground(Context context) { super(context); }

        void place(int width, int height) {
            TypedValue surface = new TypedValue();
            getContext().getTheme().resolveAttribute(android.R.attr.colorBackground, surface, true);
            paint.setColor(surface.data);
            node.setPosition(0, 0, width, height);
            var recording = node.beginRecording(width, height);
            float radius = 6f * getResources().getDisplayMetrics().density;
            recording.drawRoundRect(0, 0, width, height, radius, radius, paint);
            node.endRecording();
            invalidate();
        }

        @Override protected void onDraw(Canvas canvas) {
            if (canvas.isHardwareAccelerated() && node.hasDisplayList()) canvas.drawRenderNode(node);
        }
    }

    private native void nativeStart(View root);
    private native void nativePump();
    private native void nativeSurface(long peer, Surface surface, View root, int width, int height, float density);
    private native void nativeInsets(long peer, int left, int top, int right, int bottom, int keyboard, float density);
    private native void nativePointer(long peer, int action, int contact, float x, float y);
    private native void nativeBack(int phase, float progress);
    private native void nativeSheetDismissed(long peer);
    private native void nativeAppearance(boolean dark, float scale, int accent);
    private native void nativeActive(boolean active);
    private native void nativeEditorText(long session, String text);
    private native void nativeEditorFocus(long session, boolean active);
    private native void nativeEditorSubmit(long session);
    private native void nativeModalResult(long id, long value, boolean selected);
    private native void nativeStop();
}
