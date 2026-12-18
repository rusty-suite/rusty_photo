# Changelog

Toutes les modifications notables de ce projet sont documentées ici.

Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/)
et le projet respecte le [Versionnage sémantique](https://semver.org/lang/fr/) :
`MAJEUR.MINEUR.CORRECTIF`, tags Git `vX.Y.Z` identiques à la version de `Cargo.toml`.

## [Non publié]

## [0.1.0] - 2026-12-18

### Ajouté
- Première version de Rusty Photo : éditeur d'images à calques (superposés, déplaçables, opacité, modes de fusion), outils de retouche (pinceau, gomme, pot de peinture, dégradé, pipette, sélections rectangle / ellipse / lasso / baguette magique), dessin vectoriel modifiable (rectangles, ellipses, traits, crayon lissé, lignes brisées, texte), filtres avec aperçu, recadrage, rotation, miroir, redimensionnement.
- Ouverture de tous les formats courants (PNG, JPEG, WebP, GIF, BMP, ICO, TIFF, TGA, QOI, PNM, DDS, HDR, OpenEXR, SVG) ; export en PNG, JPEG, WebP, AVIF, GIF, BMP, TIFF, ICO, TGA, QOI, PNM, SVG et projet `.rphoto` (calques gardés).
- Détourage automatique par IA locale (U²-Net, téléchargé une fois avec vérification SHA-256, exécuté sur le PC), en calque détouré ou en sélection.
- Investigation : métadonnées (EXIF, GPS, XMP, IPTC, profil, commentaires), indices de génération par IA (C2PA, IPTC, invites Stable Diffusion / ComfyUI, logiciel), miniature intégrée, données cachées après l'image, empreinte ; vues points jaunes d'imprimante, spectre, bruit résiduel, niveau d'erreur JPEG, plans de bits ; analyse à la demande des zones copiées-collées, codes QR, points jaunes, motifs répétés et injections de prompt.
