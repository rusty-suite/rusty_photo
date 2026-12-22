# Changelog

Toutes les modifications notables de ce projet sont documentées ici.

Le format suit [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/)
et le projet respecte le [Versionnage sémantique](https://semver.org/lang/fr/) :
`MAJEUR.MINEUR.CORRECTIF`, tags Git `vX.Y.Z` identiques à la version de `Cargo.toml`.

## [Non publié]

## [0.8.0] - 2026-12-22

### Ajouté
- Les projets `.rphoto` ont leur propre icône de document dans l'explorateur (feuille sombre avec le pictogramme de Rusty Photo), distincte de l'icône du programme, et un type MIME propre sous Linux.

### Modifié
- Kit Rusty Suite v0.30.0.

## [0.7.0] - 2026-12-22

### Ajouté
- Révélateur en studio guidé (quoi révéler, sujet, isoler, résultat) avec un grand lecteur et une section « Avancé ».
- Sujet : visage détecté et suivi (UltraFace), personne détourée (MODNet), objet désigné par des clics (MobileSAM, clic gauche sujet, clic droit fond), rectangle suivi au dixième de pixel ; retouche au pinceau (ajouter / retirer) reportée sur toutes les images en suivant le sujet ; calque coloré du sujet sur l'original.
- Isolement : stabilisation du sujet (il reste immobile, seul son mouvement propre est amplifié), retrait du scintillement de la lumière lu hors du sujet, bande verrouillée sur le rythme cardiaque mesuré.
- Pouls sans contact par la méthode POS (Wang et al. 2017) sur la peau du sujet : battements par minute, qualité du signal (dB), onde, évolution dans le temps ; indice d'oxygène relatif et expérimental (rapport rouge/bleu), clairement présenté comme non médical.
- Rotation de l'affichage dans tous les lecteurs vidéo, aperçu du révélateur compris.
- Paramètres « Intelligence artificielle » : calcul sur le processeur, la carte graphique ou automatique ; moteur carte graphique ONNX Runtime (DirectML sous Windows, CUDA sous Linux) téléchargé à la demande ; état et téléchargement de chaque modèle.
- Modèles téléchargés une fois, avec accord, depuis la copie publiée par le projet (pré-version `models-1`), taille et empreinte SHA-256 vérifiées.

### Modifié
- Le détourage de l'éditeur passe par le même gestionnaire de modèles (téléchargement commun, licence affichée).
- La mesure du pouls remplace l'ancienne estimation (canal vert au centre de l'image), trompée par les variations de lumière.

## [0.6.0] - 2026-12-21

### Ajouté
- Vidéo : passage choisi sur une barre à deux poignées (nouveau sélecteur du kit), joué en boucle et utilisé par la découpe, l'analyse et le révélateur ; zoom à la molette et déplacement ; plein écran ; rotation (90°, 180°) et miroir.
- Export des vidéos au format choisi depuis chaque page vidéo : AVI (MJPEG, lisible partout, vérifié par FFmpeg), GIF animé, PNG animé sans perte, suites d'images PNG ou JPEG.
- Enquête vidéo : toutes les vues d'enquête (bruit, niveau d'erreur JPEG, contours, spectre…) appliquées image par image pendant la lecture ; export de la vidéo filtrée et des mesures image par image (CSV).
- Révélateur : aperçu en direct mis à jour tout seul à chaque réglage, calcul en pleine qualité séparé ; mode noir et blanc ; amplification jusqu'à 500 × ; catalogue de réglages (ouvrages, respiration adulte et bébé, pouls, tremblement, coque de bateau, moteur au ralenti, ventilateur, pompe, compresseur, tuyaux, haut-parleur, corde de guitare) avec la cadence de caméra nécessaire et la fréquence apparente quand la caméra est trop lente ; sujet tracé puis suivi d'une image à l'autre, ou détecté par l'IA de détourage, l'amplification restant sur le sujet ; hors du sujet : inchangé, assombri, noir et blanc ou couleur unie (fond retiré) ; spectre mesuré sur le sujet.
- Enquête image : visionneuse zoomable, plein écran, et enregistrement de la vue affichée en pleine taille au format choisi.
- Éditeur : rotation libre d'un angle quelconque, toile agrandie pour tout garder.

### Modifié
- Zones copiées-collées : chaque paire de blocs est vérifiée pixel à pixel, les zones sont regroupées d'un seul tenant et les textures répétitives (carrelage, tissu) ne sont plus signalées ; chaque zone est détaillée (position, taille, décalage, blocs vérifiés).
- Points jaunes d'imprimante : seuls les points sur fond clair comptent, et un code de suivi n'est annoncé que si les points forment une grille régulière (écart et part des points indiqués). Un grand nombre de points jaunes isolés sans grille n'est plus présenté comme un code de suivi.

## [0.5.0] - 2026-12-20

### Ajouté
- Enquête image, « Lire les données cachées » : couleur gardée sous les pixels entièrement transparents (lue en octets bruts et par ses bits de poids faible) et bits de poids faible de tous les pixels (stéganographie, par canal, bit et ordre), avec recherche de texte, de formats de fichiers connus (PNG, JPEG, ZIP, PDF, C2PA…), de codes QR, de texte écrit et d'injections de prompt sous la transparence ; flux extraits enregistrables en fichiers .bin.
- Enquête image : filigranes invisibles de Stable Diffusion lus comme le détecteur de Stability AI (message 48 bits de SDXL et des modèles récents, texte « StableDiffusionV1 » de SD 1.x), avec le nombre de bits conformes.
- Fond derrière l'image au choix (damier, noir, blanc, gris ou couleur), dans l'éditeur et dans l'enquête.
- Fichier déposé alors qu'une image est ouverte : choix entre un nouvel onglet et l'ajout en calques ; vidéo déposée alors qu'une vidéo est ouverte : l'ouvrir à la place ou l'ajouter à la fin.

### Corrigé
- Vue « Sous la transparence » : elle montrait les bords semi-transparents (lissage) comme des points suspects et ne pouvait pas montrer la vraie couleur cachée, perdue dans l'image recomposée des calques. Elle lit maintenant les pixels du fichier d'origine en pleine taille et ne montre que les pixels entièrement transparents ; le compte des pixels concernés était lui aussi faux (toujours zéro).
- Vue « Plans de bits » : calculée sur les pixels d'origine en pleine taille (la réduction d'affichage brouillait les bits).

### Modifié
- Question « Ouvrir vos images et vidéos avec Rusty Photo ? » plus claire : trois choix présentés chacun avec ce qu'il fait (ajouter au menu « Ouvrir avec », toujours ouvrir avec Rusty Photo, ne rien changer) et ce qui ne change pas, rappel de l'endroit où changer d'avis, et « Me le demander plus tard » qui repose la question au prochain lancement au lieu de la clore.

## [0.4.0] - 2026-12-19

### Ajouté
- Cinq pages : Éditeur d'images, Éditeur vidéo, Enquête image, Enquête vidéo et Révélateur.
- Vidéos et images animées : GIF, APNG, WebP animé, suites d'images numérotées, et vidéos MP4, MOV, AVI, MKV, WebM, WMV… lues par les bibliothèques FFmpeg 8.1 (LGPL). FFmpeg est téléchargé une seule fois, à la première vidéo et avec accord, depuis une copie publiée dans les releases de Rusty Photo, empreinte SHA-256 vérifiée ; seules les bibliothèques sont extraites, aucun programme n'est lancé.
- Éditeur vidéo : lecture, découpe du début et de la fin, vitesse, lecture à l'envers, export en GIF animé ou en suite de PNG, image envoyée vers l'éditeur d'images.
- Enquête vidéo : courbe du changement entre images, images répétées, coupures ou passages collés, durées anormales, sauts du bruit de la caméra, carte du mouvement, métadonnées du fichier ; une image part vers l'enquête image.
- Révélateur : amplification des petits mouvements (vibration d'une machine, respiration) et des variations de couleur (pouls) par bande de fréquences, réglages tout prêts, spectre des mouvements cliquable, fréquence dominante, pouls estimé en battements par minute ; résultat comparé à l'original, gardé ou exporté.
- Enquête image : carte du bruit par zone (zones collées, retouchées ou générées) et motifs répétés détaillés (écart en pixels, angle, force).
- Couleur précise pour le pinceau, le remplissage, le dégradé, le texte et les formes : valeurs R, V, B, opacité et code #RRGGBB.
- Explorateur de fichiers : Rusty Photo proposé dans « Ouvrir avec » pour les images et les vidéos, entrée du clic droit, demande pour devenir le programme par défaut ; question posée une fois au premier lancement.

## [0.3.0] - 2026-12-19

### Ajouté
- Plusieurs images ouvertes à la fois, chacune dans son onglet avec son historique, sa vue, sa sélection et son enquête. La croix d'un onglet (ou Ctrl+W, ou le clic du milieu) ferme seulement cette image, jamais le programme ; une image modifiée demande d'abord si elle doit être enregistrée. Ctrl+Tab passe à l'image suivante ; plusieurs fichiers peuvent être ouverts en une fois.
- Outil « Lignes de découpe » (K) : un clic par angle, double-clic, Entrée ou clic sur le premier angle pour fermer ; la forme devient la sélection.
- Outil « Sélection de couleur » (J) : tous les pixels de la couleur cliquée, dans toute l'image, selon la tolérance.
- Actions sur la sélection, dans une barre dédiée, le menu Sélection et au clavier : copier (Ctrl+C), couper (Ctrl+X), coller en nouveau calque au même endroit (Ctrl+V), supprimer, remplir avec la couleur principale, changer la couleur en gardant les ombres, copier en calque, inverser, désélectionner.
- La zone sélectionnée est teintée en plus de son contour, et reste visible jusqu'à « Désélectionner » (Ctrl+D ou Échap) ; un œil la masque au besoin.
- Outil « Mesure » (R) : longueur et angle d'une ligne ; après étalonnage sur un objet de taille connue (« cette ligne mesure 30 cm »), longueurs en mm, cm, m, pouces ou pieds.
- Investigation : générateur d'IA possible (Midjourney, DALL·E, Firefly, Stable Diffusion, Flux, Imagen, Ideogram…), d'après les métadonnées, les tailles natives et la grille de 8 pixels des modèles de diffusion latente, avec la force de chaque piste et ses raisons.

### Corrigé
- Un simple clic sur l'image avec l'outil Rectangle de sélection effaçait la sélection (par exemple celle créée par le détourage).
- Un détourage lancé puis un changement d'image ne s'applique plus à la mauvaise image.

## [0.2.0] - 2026-12-19

### Ajouté
- Investigation, nouvelles vues : détails pâles (égalisation des niveaux : texte ou filigrane presque invisible, texte blanc sur blanc), sous la transparence (couleur des pixels transparents, où une image ou un texte peut rester caché), contours (bords d'un objet collé).
- Investigation, nouvelles analyses : qualité JPEG estimée et type de tables de quantification (standard, ou propres à un appareil ou un logiciel), probabilité de données cachées dans les bits de poids faible (test du khi-deux), pixels transparents qui gardent une couleur, miniature EXIF comparée à l'image (retouche ou recadrage après la prise de vue), empreinte perceptuelle copiable pour retrouver d'autres copies.

### Modifié
- Nouveau logo propre à Rusty Photo (photo et loupe, cyan) ; la version 0.1.0 reprenait par erreur celui de Rusty NetProfile.

## [0.1.0] - 2026-12-18

### Ajouté
- Première version de Rusty Photo : éditeur d'images à calques (superposés, déplaçables, opacité, modes de fusion), outils de retouche (pinceau, gomme, pot de peinture, dégradé, pipette, sélections rectangle / ellipse / lasso / baguette magique), dessin vectoriel modifiable (rectangles, ellipses, traits, crayon lissé, lignes brisées, texte), filtres avec aperçu, recadrage, rotation, miroir, redimensionnement.
- Ouverture de tous les formats courants (PNG, JPEG, WebP, GIF, BMP, ICO, TIFF, TGA, QOI, PNM, DDS, HDR, OpenEXR, SVG) ; export en PNG, JPEG, WebP, AVIF, GIF, BMP, TIFF, ICO, TGA, QOI, PNM, SVG et projet `.rphoto` (calques gardés).
- Détourage automatique par IA locale (U²-Net, téléchargé une fois avec vérification SHA-256, exécuté sur le PC), en calque détouré ou en sélection.
- Investigation : métadonnées (EXIF, GPS, XMP, IPTC, profil, commentaires), indices de génération par IA (C2PA, IPTC, invites Stable Diffusion / ComfyUI, logiciel), miniature intégrée, données cachées après l'image, empreinte ; vues points jaunes d'imprimante, spectre, bruit résiduel, niveau d'erreur JPEG, plans de bits ; analyse à la demande des zones copiées-collées, codes QR, points jaunes, motifs répétés et injections de prompt.
