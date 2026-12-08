import SwiftUI
import Translation

@_cdecl("octara_can_translate_text")
func canTranslateText() -> Bool {
    if #available(iOS 17.4, *) { return true }
    return false
}

@_cdecl("octara_translate_text")
func translateText(_ presenter: OctaraFfiHandle, _ text: OctaraFfiStr, _ anchor: OctaraFfiRect) -> Bool {
    guard #available(iOS 17.4, *), let pointer = presenter.ptr else { return false }
    return MainActor.assumeIsolated {
        let controller = Unmanaged<UIViewController>.fromOpaque(pointer).takeUnretainedValue()
        guard let content = controller.viewIfLoaded, content.window != nil, controller.presentedViewController == nil else {
            return false
        }
        let selection = String(decoding: UnsafeBufferPointer(start: text.ptr, count: text.len), as: UTF8.self)
        let translation = TranslationController(text: selection)
        controller.addChild(translation)
        translation.view.frame = CGRect(
            x: CGFloat(anchor.x), y: CGFloat(anchor.y),
            width: CGFloat(anchor.width), height: CGFloat(anchor.height)
        )
        translation.view.backgroundColor = .clear
        content.addSubview(translation.view)
        translation.didMove(toParent: controller)
        return true
    }
}

@available(iOS 17.4, *)
@MainActor
private final class TranslationController: UIHostingController<TranslationAnchor> {
    init(text: String) {
        super.init(rootView: TranslationAnchor(text: text))
        rootView.dismiss = { [weak self] in
            guard let self else { return }
            willMove(toParent: nil)
            view.removeFromSuperview()
            removeFromParent()
        }
    }

    @MainActor required dynamic init?(coder: NSCoder) { nil }
}

@available(iOS 17.4, *)
@MainActor
private struct TranslationAnchor: View {
    let text: String
    var dismiss: () -> Void = {}
    @State private var active = false

    var body: some View {
        Color.clear
            .accessibilityHidden(true)
            .translationPresentation(isPresented: $active, text: text)
            .onAppear { active = true }
            .onChange(of: active) {
                if !active { dismiss() }
            }
    }
}
