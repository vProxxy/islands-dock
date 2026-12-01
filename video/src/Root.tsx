import { Composition } from "remotion";
import { Showcase, SHOWCASE_FRAMES } from "./Showcase";
import "@fontsource/space-grotesk/400.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/600.css";
import "@fontsource/space-grotesk/700.css";
import "@fontsource/rajdhani/700.css";
import "@fontsource/jetbrains-mono/700.css";
import "@fontsource/fraunces/700.css";

export const Root = () => (
  <Composition id="Showcase" component={Showcase} durationInFrames={SHOWCASE_FRAMES} fps={30} width={1920} height={1080} />
);
