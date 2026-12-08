package dev.octara.host;

import android.content.Context;
import android.graphics.Rect;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.FrameLayout;

/** A native editing bar positioned against the currently animated IME inset. */
final class EditorAccessory extends FrameLayout {
    private final int[] location = new int[2];
    private final int heightPx;

    EditorAccessory(Context context, Runnable onDone) {
        super(context);
        heightPx = Math.round(44f * getResources().getDisplayMetrics().density);
        TypedValue background = new TypedValue();
        if (getContext().getTheme().resolveAttribute(android.R.attr.colorBackground, background, true)) {
            setBackgroundColor(background.data);
        }
        Button done = new Button(context);
        done.setText("Done");
        done.setOnClickListener(view -> onDone.run());
        addView(done, new FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT, Gravity.END));
        setVisibility(View.GONE);
    }

    void attach(FrameLayout content) {
        if (getParent() == content) return;
        if (getParent() instanceof ViewGroup previous) previous.removeView(this);
        content.addView(this, new FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, heightPx, Gravity.BOTTOM));
    }

    void update(WindowInsets insets, Rect window, boolean active) {
        int keyboard = insets == null ? 0 : insets.getInsets(WindowInsets.Type.ime()).bottom;
        if (!active || keyboard == 0 || !(getParent() instanceof FrameLayout content)) {
            setVisibility(View.GONE);
            return;
        }
        content.getLocationOnScreen(location);
        int keyboardTop = window.bottom - keyboard;
        int overlap = Math.max(0, location[1] + content.getHeight() - keyboardTop);
        if (content.getHeight() - overlap < heightPx) {
            setVisibility(View.GONE);
            return;
        }
        FrameLayout.LayoutParams params = (FrameLayout.LayoutParams)getLayoutParams();
        if (params.bottomMargin != overlap) {
            params.bottomMargin = overlap;
            setLayoutParams(params);
        }
        setVisibility(View.VISIBLE);
    }
}
