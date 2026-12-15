import CoreHaptics
import Foundation
import UIKit

@MainActor
public final class HapticsManager {
    public var enabled: Bool = true

    private var engine: CHHapticEngine?
    private var engineNeedsStart = true
    private let supportsCoreHaptics: Bool

    private let lightImpact = UIImpactFeedbackGenerator(style: .light)
    private let mediumImpact = UIImpactFeedbackGenerator(style: .medium)
    private let rigidImpact = UIImpactFeedbackGenerator(style: .rigid)
    private let softImpact = UIImpactFeedbackGenerator(style: .soft)

    public init() {
        self.supportsCoreHaptics = CHHapticEngine.capabilitiesForHardware().supportsHaptics
        prepareFallbackGenerators()
    }

    public func prepare() {
        guard enabled else { return }
        if supportsCoreHaptics {
            ensureEngineReady()
        } else {
            prepareFallbackGenerators()
        }
    }

    public func play(_ cue: HapticCue) {
        guard enabled else { return }
        if supportsCoreHaptics && playCoreHaptic(cue) {
            return
        }
        playFallback(cue)
    }

    private func prepareFallbackGenerators() {
        lightImpact.prepare()
        mediumImpact.prepare()
        rigidImpact.prepare()
        softImpact.prepare()
    }

    private func ensureEngineReady() {
        if engine == nil {
            do {
                let created = try CHHapticEngine()
                created.isAutoShutdownEnabled = true
                created.resetHandler = { [weak self] in
                    Task { @MainActor in
                        self?.engineNeedsStart = true
                    }
                }
                created.stoppedHandler = { [weak self] _ in
                    Task { @MainActor in
                        self?.engineNeedsStart = true
                    }
                }
                engine = created
                engineNeedsStart = true
            } catch {
                engine = nil
                return
            }
        }
        if engineNeedsStart, let engine {
            do {
                try engine.start()
                engineNeedsStart = false
            } catch {
                engineNeedsStart = true
            }
        }
    }

    private func playCoreHaptic(_ cue: HapticCue) -> Bool {
        ensureEngineReady()
        guard let engine, !engineNeedsStart else { return false }

        let events: [CHHapticEvent]
        switch cue {
        case .tap:
            events = [transient(intensity: 0.48, sharpness: 0.65, at: 0)]
        case .rightClick:
            events = [
                transient(intensity: 0.62, sharpness: 0.72, at: 0),
                transient(intensity: 0.42, sharpness: 0.55, at: 0.045),
            ]
        case .middleClick:
            events = [transient(intensity: 0.65, sharpness: 0.58, at: 0)]
        case .dragStart:
            events = [transient(intensity: 0.78, sharpness: 0.85, at: 0)]
        case .dragEnd:
            events = [transient(intensity: 0.40, sharpness: 0.40, at: 0)]
        case .pinch:
            events = [transient(intensity: 0.52, sharpness: 0.50, at: 0)]
        case .threeFinger:
            events = [transient(intensity: 0.72, sharpness: 0.76, at: 0)]
        }

        do {
            let pattern = try CHHapticPattern(events: events, parameters: [])
            let player = try engine.makePlayer(with: pattern)
            try player.start(atTime: CHHapticTimeImmediate)
            return true
        } catch {
            engineNeedsStart = true
            return false
        }
    }

    private func transient(intensity: Float, sharpness: Float, at time: TimeInterval) -> CHHapticEvent {
        CHHapticEvent(
            eventType: .hapticTransient,
            parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: intensity),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: sharpness),
            ],
            relativeTime: time
        )
    }

    private func playFallback(_ cue: HapticCue) {
        switch cue {
        case .tap:
            lightImpact.impactOccurred(intensity: 0.65)
            lightImpact.prepare()
        case .rightClick:
            mediumImpact.impactOccurred(intensity: 0.8)
            mediumImpact.prepare()
        case .middleClick:
            mediumImpact.impactOccurred(intensity: 0.75)
            mediumImpact.prepare()
        case .dragStart:
            rigidImpact.impactOccurred(intensity: 0.9)
            rigidImpact.prepare()
        case .dragEnd:
            softImpact.impactOccurred(intensity: 0.65)
            softImpact.prepare()
        case .pinch:
            lightImpact.impactOccurred(intensity: 0.7)
            lightImpact.prepare()
        case .threeFinger:
            mediumImpact.impactOccurred(intensity: 0.85)
            mediumImpact.prepare()
        }
    }
}
