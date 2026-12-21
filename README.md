# Rusty Photo

Éditeur d'images de la **Rusty Suite** : retouche, calques superposés et déplaçables,
dessin vectoriel, filtres, détourage automatique par IA locale, et **investigation**
d'images (métadonnées, indices de génération par IA, points jaunes d'imprimante, motifs,
injections de prompt).

## Fonctionnalités

- **Formats** : ouverture de PNG, JPEG, WebP, GIF, BMP, ICO, TIFF, TGA, QOI, PNM, DDS, HDR,
  OpenEXR, Farbfeld et SVG (format reconnu d'après le contenu). Export en PNG, JPEG
  (qualité réglable), WebP, AVIF, GIF, BMP, TIFF, ICO, TGA, QOI, PNM, SVG (formes et textes
  restent vectoriels) et projet `.rphoto` qui garde tous les calques.
- **Calques** : images superposées et déplacées librement, opacité, modes de fusion
  (produit, superposition claire, incrustation, obscurcir, éclaircir, différence),
  ordre, duplication, fusion, aplatissement. Ajout d'images en calques (bouton ou dépôt de
  fichiers sur la fenêtre).
- **Retouche** : pinceau (taille, dureté, opacité), gomme, pot de peinture, dégradé,
  pipette ; sélections rectangle, ellipse, lasso et baguette magique (ajouter, retirer,
  croiser, inverser, bords adoucis) ; recadrage, rotation, miroir, redimensionnement.
- **Dessin vectoriel** (inspiré d'Inkscape) : rectangles à coins arrondis, ellipses,
  traits, crayon à main levée lissé en courbes, lignes brisées, texte ; chaque forme reste
  modifiable (remplissage, contour, épaisseur, rotation, taille, texte).
- **Filtres** avec aperçu en direct : luminosité, contraste, teinte et saturation,
  niveaux, contraste automatique, niveaux de gris, sépia, négatif, seuil, postérisation,
  flou, netteté, contours, relief, réduction du bruit, pixellisation, vignette, bruit ;
  limités à la sélection s'il y en a une.
- **Détourage automatique** : un modèle d'IA (U²-Net, Apache-2.0) trouve le sujet et rend
  le fond transparent, en calque détouré ou en sélection à affiner. Le modèle (4,6 Mo) est
  téléchargé une fois, à la première utilisation, empreinte SHA-256 vérifiée ; tout se
  passe sur le PC, l'image n'est envoyée nulle part.
- **Plusieurs images ouvertes**, une par onglet (historique, vue et sélection propres) ;
  fermer un onglet ne ferme jamais le programme.
- **Sélections** : rectangle, ellipse, lasso, lignes de découpe (un clic par angle),
  baguette magique, sélection d'une couleur dans toute l'image ; copier, couper, coller,
  supprimer, remplir, changer la couleur en gardant les ombres. La zone sélectionnée
  reste teintée et visible jusqu'à « Désélectionner ».
- **Mesure** : longueur et angle d'une ligne, en unité réelle après étalonnage sur un
  objet de taille connue.
- **Vidéos et images animées** (GIF, APNG, WebP, MP4, MOV, AVI, MKV, WebM…) : éditeur
  vidéo (découpe, vitesse, export GIF ou PNG), enquête vidéo (images répétées, coupures,
  bruit, carte du mouvement) et **Révélateur** qui amplifie les mouvements et couleurs
  invisibles à l'œil (vibrations, respiration, pouls). Les vidéos sont lues par les
  bibliothèques FFmpeg (LGPL), téléchargées une fois avec accord, sans programme lancé.
- **Révélateur** (studio en 4 étapes : quoi révéler, sujet, isoler, résultat) :
  - sujet : visage suivi (IA), personne détourée (IA), objet désigné par des clics (IA),
    ou rectangle suivi au dixième de pixel ; retouche au pinceau (ajouter / retirer) qui
    suit le sujet ; fond gardé, assombri, gris ou remplacé par une couleur ;
  - isolement : sujet immobilisé (stabilisation), scintillement de la lumière retiré
    (lu hors du sujet), bande verrouillée sur le rythme cardiaque mesuré ;
  - pouls sans contact (méthode POS, Wang et al. 2017, robuste aux mouvements et à la
    lumière) : onde, battements par minute au fil du temps, qualité du signal ; indice
    d'oxygène **relatif et expérimental** (rapport rouge/bleu), qui n'est ni une
    saturation en % ni une mesure médicale ;
  - catalogue de réglages (moteurs, pompes, respiration, pouls…) avec la cadence de
    caméra nécessaire (Nyquist) ; aperçu en direct ; export AVI, GIF, APNG ou suites.
- **Lecteurs vidéo** : rotation de l'affichage (aperçu compris), zoom, plein écran,
  passage en boucle.
- **IA locale** : modèles téléchargés une fois à la première utilisation, avec accord,
  empreinte SHA-256 vérifiée, exécutés sur le PC (processeur, ou carte graphique au
  choix : DirectML sous Windows, CUDA sous Linux). Les images ne sont jamais envoyées.
- **Ouvrir avec Rusty Photo** depuis l'explorateur, ou programme par défaut.
- **Investigation** :
  - métadonnées EXIF (appareil, réglages), position GPS, XMP, IPTC, profil de couleur,
    commentaires, textes PNG ;
  - indices de génération par IA : identifiants de contenu C2PA, type de source IPTC
    « généré par IA », invites de Stable Diffusion / ComfyUI enregistrées dans le PNG,
    logiciel générateur (Midjourney, DALL·E, Firefly…) ;
  - miniature intégrée (peut montrer l'image avant retouche), données cachées après la
    fin de l'image (extraction possible), empreinte SHA-256 ;
  - vues d'analyse : points jaunes d'imprimante (code de suivi des imprimantes laser
    couleur), spectre de fréquences (motifs répétés, traces de générateurs), bruit
    résiduel, niveau d'erreur JPEG (zones retouchées), plans de bits (stéganographie),
    détails pâles (texte ou filigrane presque invisible), couleur cachée sous la
    transparence, contours (bords d'un objet collé) ;
  - analyse à la demande : zones copiées-collées dans l'image, codes QR, comptage des
    points jaunes, force du motif répété, injections de prompt (texte lu dans l'image,
    y compris très pâle, et dans les métadonnées ; même analyse que Rusty PDF), qualité
    JPEG et type de tables (logiciel courant ou appareil/logiciel précis), test
    statistique de données cachées dans les bits de poids faible, pixels transparents
    qui gardent une couleur, miniature EXIF comparée à l'image, empreinte perceptuelle
    (pour retrouver d'autres copies), filigranes invisibles de Stable Diffusion (SDXL,
    SD 1.x), lecture des données cachées sous la transparence et dans les bits de poids
    faible (texte, fichiers, QR), générateur d'IA possible (métadonnées, tailles
    natives, grille de 8 pixels des modèles de diffusion latente).
  Un filigrane invisible du type SynthID ne se décode pas sans la clé de son éditeur :
  l'investigation montre des indices, pas des preuves.
- 7 langues (EN, FR, DE, IT, CH-fr, CH-de, CH-it), interface Rusty Suite, mise à jour
  intégrée avec contrôle SHA-256 et retour arrière automatique.
- **Portable** : un seul exécutable ; réglages, journal et modèles d'IA dans
  `rusty_photo-data` à côté de lui.

## Raccourcis

Ctrl+Z / Ctrl+Y annuler / rétablir, Ctrl+S enregistrer le projet, Ctrl+O ouvrir, Ctrl+A /
Ctrl+D tout sélectionner / désélectionner, Suppr effacer (forme ou pixels sélectionnés),
Ctrl+0 ajuster, Ctrl + molette zoomer, Espace ou bouton du milieu pour déplacer la vue ;
outils : V déplacer, M sélection, L lasso, W baguette, B pinceau, E gomme, G pot de
peinture, I pipette, U rectangle, P crayon, T texte, C recadrer, H main.

## Limites connues

- AVIF : export seulement (la lecture demanderait une bibliothèque C).
- Les images sont travaillées en 8 bits par canal (une image 16 bits est convertie).
- Pouls : il faut au moins 5 s de vidéo, 8 images/s ou plus et de la peau visible sous
  une lumière stable ; la compression vidéo forte peut effacer ces variations minimes.
- Sur le processeur, le détourage de personne est calculé toutes les 0,5 s et suit la
  personne entre deux (toutes les images avec la carte graphique).
- Carte graphique sous Linux : NVIDIA avec pilote et CUDA 13 installés.
- Reconnaissance du texte des images (injections de prompt) : Windows seulement pour
  l'instant ; sous Linux, seules les métadonnées sont analysées.

## Compilation

```
cargo build --release
```

## Licences

GPL-3.0-or-later. Modèles d'IA téléchargés à la demande : U²-Net (Apache-2.0, Xuebin
Qin et al.), MODNet (Apache-2.0, Ke et al.), MobileSAM (Apache-2.0, Zhang et al.),
UltraFace RFB-320 (MIT, Linzaer). Moteur carte graphique : ONNX Runtime (MIT, Microsoft)
et DirectML (licence Microsoft, redistribuable). Inférence sur processeur : tract
(MIT/Apache-2.0). Police
Inter (OFL) fournie par le kit Rusty Suite.
